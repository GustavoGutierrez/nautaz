//! Spec 023: `expect` on the CEF engine. The page probe only observes (raw flags, values,
//! counts); the pass/fail decision, `not`, redaction and messages are pure
//! (`nautaz_protocol::expect`). Retries poll like `wait`: cancellation generations,
//! renderer crash, cooperative pump/sleep (spec 016) and a bounded deadline.
//!
//! Spec 029: `crossOriginFrames:true` runs the same probe inside every cross-origin frame
//! (OOPIF), like `snapshot` F24, and merges the matches with `f<n>:r<m>` refs and
//! `frameId`; visual references live in the configurable baselines folder; antialiased
//! pixels are ignored unless `ignoreAntialiasing:false`.

use super::{
    CONTENT_HELPERS, CancelContext, CaptureClip, CaptureImage, CaptureMode, CommandError,
    EXPECT_PROBE_BODY, Engine, FIRST_FRAME_TIMEOUT, MASK_RECT_BODY, MAX_PROBED_FRAMES, Page,
    SnapshotQuery, check_ref, element_image, enumerate_frames, frame_by_number, probe_error,
    ref_target, require_top_level_ref, run_probe, snapshot_cross_origin_frames, unix_time_ms,
    wait_first_frame,
};
use cef::ImplBrowser;
use nautaz_protocol::{
    Assertion, EXPECT_MAX_CANDIDATES, EXPECT_PROBE_MATCH_LIMIT, ElementObservation,
    ExpectObservation, ExpectOutcome, ExpectQuery, LocatorStrategy, MaskArea, PixelRect, compare,
    expect_failure, expect_success, frame_id, frame_reference, mask_in_image, redact_display_url,
    screenshot_mode,
};
use nautaz_runtime::visual::{VisualEnvironment, VisualPage, expect_visual};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Budget of one observation probe (a slow page is retried, like `wait`).
const EXPECT_PROBE_TIMEOUT: Duration = Duration::from_millis(2000);

fn navigation_id(page: &Page) -> u64 {
    page.shared.lock().unwrap().state.navigation_id
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

/// Spec 029 R1: cross-origin frames of the page with a binding to their hosting
/// `<iframe>` (what makes `f<n>:r<m>` refs actionable). Frames still unbound are bound
/// once through the F24 snapshot machinery; `tried` remembers which set was already tried
/// so a frame that cannot be hosted does not cost a snapshot per attempt.
pub(super) fn bound_cross_origin_frames(page: &Page, tried: &mut Option<Vec<u32>>) -> Vec<u32> {
    let entries = enumerate_frames(page);
    let cross: Vec<&super::FrameEntry> = entries
        .iter()
        .filter(|entry| entry.cross_origin)
        .take(MAX_PROBED_FRAMES)
        .collect();
    let unbound = |page: &Page| -> Vec<u32> {
        let surface = page.shared.lock().unwrap();
        cross
            .iter()
            .filter(|entry| {
                surface
                    .frame_bindings
                    .get(&entry.number)
                    .is_none_or(|binding| binding.cef_id != entry.cef_id)
            })
            .map(|entry| entry.number)
            .collect()
    };
    let missing = unbound(page);
    if !missing.is_empty() && tried.as_ref() != Some(&missing) {
        let bind: Result<SnapshotQuery, _> = serde_json::from_value(json!({
            "crossOriginFrames": true,
            "limit": 1,
        }));
        if let Ok(bind) = bind {
            let _ = snapshot_cross_origin_frames(page, &bind);
        }
        *tried = Some(unbound(page));
    }
    let surface = page.shared.lock().unwrap();
    cross
        .iter()
        .filter(|entry| {
            surface
                .frame_bindings
                .get(&entry.number)
                .is_some_and(|binding| binding.cef_id == entry.cef_id)
        })
        .map(|entry| entry.number)
        .collect()
}

/// Run the observation probe in one frame and parse its answer.
fn probe_frame(page: &Page, frame: &cef::Frame, options: &Value) -> Result<Value, CommandError> {
    let script = format!("{CONTENT_HELPERS}{EXPECT_PROBE_BODY}").replace(
        "__OPTIONS__",
        &serde_json::to_string(options).expect("options serialize"),
    );
    let value = run_probe(&page.shared, frame, &script, EXPECT_PROBE_TIMEOUT)?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    Ok(value)
}

fn parse_elements(value: &Value, key: &str) -> Result<Vec<ElementObservation>, CommandError> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(list) => serde_json::from_value(list.clone()).map_err(|error| {
            CommandError::probe_failed(format!("invalid expect probe {key}: {error}"))
        }),
    }
}

/// Spec 029 R1: merge what the probe saw inside each bound cross-origin frame.
fn observe_cross_origin(
    page: &Page,
    options: &Value,
    frames: &[u32],
    observation: &mut ExpectObservation,
) -> Result<(), CommandError> {
    for &number in frames {
        // A frame that went away between enumeration and probing is simply not there.
        let Ok(frame) = frame_by_number(page, number) else {
            continue;
        };
        let value = probe_frame(page, &frame, options)?;
        if let Some(text) = value.get("pageText").and_then(Value::as_str) {
            let page_text = observation.page_text.get_or_insert_with(String::new);
            page_text.push('\n');
            page_text.push_str(text);
            observation.page_text_truncated |=
                value["pageTextTruncated"].as_bool().unwrap_or(false);
            continue;
        }
        let qualify = |mut elements: Vec<ElementObservation>| {
            for element in &mut elements {
                element.reference = frame_reference(number, &element.reference);
                element.frame_id = Some(frame_id(number));
            }
            elements
        };
        observation.total = observation
            .total
            .saturating_add(value["total"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32);
        let room = EXPECT_PROBE_MATCH_LIMIT.saturating_sub(observation.matches.len());
        observation.matches.extend(
            qualify(parse_elements(&value, "matches")?)
                .into_iter()
                .take(room),
        );
        let room = EXPECT_MAX_CANDIDATES.saturating_sub(observation.near.len());
        observation.near.extend(
            qualify(parse_elements(&value, "near")?)
                .into_iter()
                .take(room),
        );
    }
    Ok(())
}

/// One observation: URL/title from the host state, the rest from the probe (and, with
/// `crossOriginFrames`, from the probe inside each cross-origin frame).
fn observe(
    page: &Page,
    query: &ExpectQuery,
    tried: &mut Option<Vec<u32>>,
) -> Result<ExpectObservation, CommandError> {
    let mut observation = {
        let surface = page.shared.lock().unwrap();
        ExpectObservation {
            url: surface.state.url.clone(),
            title: surface.state.title.clone(),
            ..Default::default()
        }
    };
    let Some(mut options) = query.probe_options() else {
        return Ok(observation);
    };
    let mut frame_number = None;
    let frame = match query.locator().map(|locator| locator.strategy()) {
        Some(Ok(LocatorStrategy::Ref {
            reference,
            revision,
        })) => {
            let target = check_ref(page, reference, revision)
                .and_then(|_| ref_target(page, reference, revision));
            match target {
                Ok(target) => {
                    options["ref"] = json!(target.local);
                    options["expect"] =
                        serde_json::from_str(&target.expect()).unwrap_or(Value::Null);
                    frame_number = target.number;
                    target.frame
                }
                // Identity mode: a gone frame or element is simply no match.
                Err(error) if error.code == "STALE_REFERENCE" && revision.is_none() => {
                    return Ok(observation);
                }
                Err(error) => return Err(error),
            }
        }
        _ => {
            options["ref"] = Value::Null;
            options["expect"] = Value::Null;
            page.browser.main_frame().ok_or("Missing frame")?
        }
    };
    let value = probe_frame(page, &frame, &options)?;
    observation.page_text = value
        .get("pageText")
        .and_then(Value::as_str)
        .map(str::to_string);
    observation.page_text_truncated = value["pageTextTruncated"].as_bool().unwrap_or(false);
    observation.total = value["total"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
    observation.matches = parse_elements(&value, "matches")?;
    observation.near = parse_elements(&value, "near")?;
    if let Some(number) = frame_number {
        for element in observation
            .matches
            .iter_mut()
            .chain(observation.near.iter_mut())
        {
            element.reference = frame_reference(number, &element.reference);
            element.frame_id = Some(frame_id(number));
        }
    }
    if query.cross_origin_frames {
        let frames = bound_cross_origin_frames(page, tried);
        observe_cross_origin(page, &options, &frames, &mut observation)?;
    }
    Ok(observation)
}

/// DOM/URL/title assertions: observe and decide until it passes or the deadline expires.
pub(super) fn expect_dom(
    page: &Page,
    query: &ExpectQuery,
    cancel: &CancelContext,
) -> Result<Value, CommandError> {
    let started = Instant::now();
    let timeout = Duration::from_millis(query.timeout_ms());
    let poll = Duration::from_millis(query.effective_poll_ms());
    let mut attempts = 0u32;
    let mut last: Option<ExpectOutcome> = None;
    let mut last_probe: Option<String> = None;
    let mut tried_bindings: Option<Vec<u32>> = None;
    loop {
        cancel.check("expect", false)?;
        if let Some(error) = page.shared.lock().unwrap().state.renderer_crashed() {
            return Err(error);
        }
        attempts += 1;
        match observe(page, query, &mut tried_bindings) {
            Ok(observation) => {
                let outcome = compare(query, &observation);
                if outcome.passed {
                    return Ok(expect_success(
                        query,
                        &outcome,
                        attempts,
                        elapsed_ms(started),
                        navigation_id(page),
                    ));
                }
                last = Some(outcome);
            }
            Err(error) if error.code == "PROBE_FAILED" => last_probe = Some(error.message),
            Err(error) => return Err(error),
        }
        cancel.check("expect", false)?;
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            return Err(match last {
                Some(outcome) => expect_failure(
                    query,
                    &outcome,
                    attempts,
                    elapsed_ms(started),
                    navigation_id(page),
                    last_probe.as_deref(),
                ),
                None => CommandError::new(
                    "PROBE_FAILED",
                    format!(
                        "expect could not observe the page in {attempts} attempts: {}",
                        last_probe.unwrap_or_default()
                    ),
                ),
            });
        }
        crate::pump::wait_pump();
        crate::pump::pause(poll.min(timeout.saturating_sub(elapsed)));
    }
}

/// The capture of a visual assertion and its top-left corner in viewport CSS px.
fn visual_capture(
    page: &Page,
    mode: CaptureMode,
    reference: Option<&str>,
    revision: Option<u64>,
    clip: Option<&CaptureClip>,
) -> Result<(CaptureImage, (i32, i32)), CommandError> {
    match mode {
        CaptureMode::Viewport => super::capture_frame(page, None).map(|(image, _)| (image, (0, 0))),
        CaptureMode::Clip => {
            let clip = clip.ok_or_else(|| CommandError::invalid_argument("clip is required"))?;
            let (image, _) = super::capture_frame(page, None)?;
            Ok((image.crop(clip)?, (clip.x, clip.y)))
        }
        CaptureMode::Element => {
            let reference =
                reference.ok_or_else(|| CommandError::invalid_argument("ref is required"))?;
            let element = element_image(page, reference, revision)?;
            Ok((element.image, (element.rect.x, element.rect.y)))
        }
        CaptureMode::FullPage => Err(CommandError::invalid_argument(
            "expect screenshot does not support fullPage",
        )),
    }
}

fn mask_rects(
    page: &Page,
    masks: &[MaskArea],
    origin: (i32, i32),
    size: (u32, u32),
) -> Result<Vec<PixelRect>, CommandError> {
    let mut rects = Vec::new();
    for mask in masks {
        let rect = match &mask.reference {
            Some(reference) => {
                require_top_level_ref(reference, "expect screenshot mask")?;
                check_ref(page, reference, None)?;
                let frame = page.browser.main_frame().ok_or("Missing frame")?;
                let body =
                    MASK_RECT_BODY.replace("__REF__", &serde_json::to_string(reference).unwrap());
                let value = run_probe(&page.shared, &frame, &body, EXPECT_PROBE_TIMEOUT)?;
                if let Some(error) = probe_error(&value) {
                    return Err(error);
                }
                let number = |key: &str| value["rect"][key].as_i64().unwrap_or(0);
                (
                    number("x").clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                    number("y").clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                    number("width").clamp(0, u32::MAX as i64) as u32,
                    number("height").clamp(0, u32::MAX as i64) as u32,
                )
            }
            None => (
                mask.x.unwrap_or(0),
                mask.y.unwrap_or(0),
                mask.width.unwrap_or(0),
                mask.height.unwrap_or(0),
            ),
        };
        rects.extend(mask_in_image(rect, origin, size));
    }
    Ok(rects)
}

/// The visual assertion of `nautaz_runtime::visual` over a CEF page.
struct CefVisual<'a> {
    page: &'a Page,
    query: &'a ExpectQuery,
    cancel: &'a CancelContext,
}

impl VisualPage for CefVisual<'_> {
    fn environment(&self) -> VisualEnvironment {
        let surface = self.page.shared.lock().unwrap();
        VisualEnvironment {
            dpr: surface.state.emulation.dpr.unwrap_or(1.0),
            user_agent: surface.state.emulation.user_agent.clone(),
            url: redact_display_url(&surface.state.url),
            engine: crate::engine_identity(),
        }
    }
    fn navigation_id(&self) -> u64 {
        navigation_id(self.page)
    }
    fn capture(&mut self) -> Result<(CaptureImage, (i32, i32)), CommandError> {
        let Assertion::Screenshot {
            mode,
            reference,
            revision,
            clip,
            ..
        } = &self.query.assertion
        else {
            unreachable!("visual assertion")
        };
        let mode = screenshot_mode(*mode, reference.as_deref(), clip.as_ref());
        visual_capture(
            self.page,
            mode,
            reference.as_deref(),
            *revision,
            clip.as_ref(),
        )
    }
    fn masks(
        &mut self,
        masks: &[MaskArea],
        origin: (i32, i32),
        size: (u32, u32),
    ) -> Result<Vec<PixelRect>, CommandError> {
        mask_rects(self.page, masks, origin, size)
    }
    fn check(&self) -> Result<(), CommandError> {
        self.cancel.check("expect", false)?;
        match self.page.shared.lock().unwrap().state.renderer_crashed() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    fn pause(&self, duration: Duration) {
        crate::pump::wait_pump();
        crate::pump::pause(duration);
    }
}

impl Engine {
    /// `expect`: read-only (no lease) except `updateBaseline`, which writes a reference.
    pub(super) fn execute_expect(&mut self, query: ExpectQuery) -> Result<Value, CommandError> {
        let space = query.space.clone();
        let page = self.pages.get(&space).ok_or("Unknown space")?;
        if query.requires_lease() {
            page.shared
                .lock()
                .unwrap()
                .state
                .check_lease(query.lease.as_deref(), unix_time_ms())?;
        }
        let cancel = CancelContext::new(self.cancel.clone(), &space);
        if !matches!(query.assertion, Assertion::Screenshot { .. }) {
            return expect_dom(page, &query, &cancel);
        }
        let (mut value, hidden) = self.with_overlays_hidden(&space, |engine| {
            let page = engine.pages.get(&space).ok_or("Unknown space")?;
            wait_first_frame(page, FIRST_FRAME_TIMEOUT);
            expect_visual(
                &mut CefVisual {
                    page,
                    query: &query,
                    cancel: &cancel,
                },
                &query,
            )
        })?;
        if hidden {
            value["overlaysHidden"] = json!(true);
        }
        Ok(value)
    }
}
