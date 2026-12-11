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
    CONTENT_HELPERS, CancelContext, CaptureClip, CaptureImage, CaptureMode, CommandError, Engine,
    FIRST_FRAME_TIMEOUT, MAX_PROBED_FRAMES, Page, SnapshotQuery, check_ref, element_image,
    enumerate_frames, frame_by_number, probe_error, ref_target, require_top_level_ref, run_probe,
    snapshot_cross_origin_frames, unix_time_ms, wait_first_frame, write_png,
};
use cef::ImplBrowser;
use nautaz_protocol::{
    Assertion, BaselineMeta, DiffOptions, EXPECT_MAX_CANDIDATES, EXPECT_PROBE_MATCH_LIMIT,
    ElementObservation, ExpectObservation, ExpectOutcome, ExpectQuery, LocatorStrategy, MaskArea,
    PixelRect, VisualCheck, compare, compare_images_with, environment_mismatch, expect_failure,
    expect_success, frame_id, frame_reference, mask_in_image, redact_display_url,
    render_diff_image_with, screenshot_mode, visual_outcome,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Budget of one observation probe (a slow page is retried, like `wait`).
const EXPECT_PROBE_TIMEOUT: Duration = Duration::from_millis(2000);

/// Observation probe. `pageText`: visible text of the document, open shadow roots and
/// same-origin iframes. `elements`: the locator's candidates (visible ones, or the ref's
/// element as is) with raw flags; it never decides whether the assertion passes.
const EXPECT_PROBE_BODY: &str = r#"
const norm = (s) => String(s == null ? '' : s).replace(/\s+/g, ' ').trim();
const cut = (s, n) => { s = String(s == null ? '' : s); return s.length > n ? s.slice(0, n) : s; };
if (options.mode === 'pageText') {
  const parts = [document.body ? (document.body.innerText || '') : ''];
  for (const root of deepRoots(document).slice(1)) parts.push(rootText(root));
  const text = parts.join('\n');
  const truncated = text.length > options.maxChars;
  send({ pageText: truncated ? text.slice(0, options.maxChars) : text, pageTextTruncated: truncated });
  return;
}
const loc = options.locator;
const active = deepActive(document);
const checkedOf = (el, tag) => {
  const type = tag === 'input' ? (el.type || '').toLowerCase() : '';
  if (type === 'checkbox' || type === 'radio') return !!el.checked;
  const aria = el.getAttribute('aria-checked');
  if (aria === 'true') return true;
  if (aria === 'false' || aria === 'mixed') return false;
  return null;
};
const disabledOf = (el) => {
  try { if (el.matches(':disabled')) return true; } catch (_) {}
  return !!el.closest('[aria-disabled="true"]');
};
const valueOf = (el, tag) => {
  if (tag === 'input' || tag === 'textarea' || tag === 'select') return el.value;
  if (el.isContentEditable) return el.innerText;
  return el.value === undefined || el.value === null ? '' : el.value;
};
const observe = (el) => {
  const tag = el.tagName.toLowerCase();
  const out = {
    ref: refFor(el), tag, role: roleOf(el, tag), name: norm(nameOf(el)).slice(0, 200),
    visible: isVisible(el), enabled: !disabledOf(el), checked: checkedOf(el, tag),
    focused: el === active, editable: isEditable(el), sensitive: isSensitiveField(el)
  };
  if (options.value) out.value = cut(valueOf(el, tag), options.maxChars);
  if (options.text) out.text = cut(el.innerText || el.textContent || '', options.maxChars);
  if (options.attribute) {
    out.hasAttribute = el.hasAttribute(options.attribute);
    out.attribute = out.hasAttribute ? cut(el.getAttribute(options.attribute), options.maxChars) : null;
  }
  return out;
};
const brief = (el) => ({ ref: refFor(el), role: roleOf(el, el.tagName.toLowerCase()), name: norm(nameOf(el)).slice(0, 80) });
if (loc.strategy === 'ref') {
  let el = null;
  try { el = resolveRef(options.ref, options.expect); } catch (error) {
    // Identity mode: a disconnected element is no match; strict mode reports STALE_REFERENCE.
    if (options.expect !== null) throw error;
  }
  const matches = el ? [observe(el)] : [];
  send({ total: matches.length, matches, near: [] });
  return;
}
const roots = deepRoots(document);
const each = (fn) => {
  for (const root of roots) for (const el of root.querySelectorAll('*')) if (!isCanopyHost(el)) fn(el);
};
let candidates = [];
if (loc.strategy === 'selector') {
  if (!validSelector(loc.selector)) throw new Error('INVALID_SELECTOR:' + loc.selector);
  candidates = findAll(loc.selector, true).filter((el) => !isCanopyHost(el));
} else if (loc.strategy === 'role') {
  const role = loc.role.toLowerCase();
  each((el) => { if (roleOf(el, el.tagName.toLowerCase()).toLowerCase() === role) candidates.push(el); });
} else if (loc.strategy === 'name') {
  // Spec 025: any element with a non-empty role (the name filter follows).
  each((el) => { if (roleOf(el, el.tagName.toLowerCase())) candidates.push(el); });
} else if (loc.strategy === 'text') {
  // The innermost elements whose visible text matches (spec 025: the shared
  // `nameMatches` rule; `exact:false` = case-insensitive substring, `true` = whole text).
  const wanted = loc.text;
  const squeezed = wanted.replace(/\s+/g, '').toLowerCase();
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'TITLE', 'HTML', 'BODY']);
  const has = (el) => !SKIP.has(el.tagName)
    && (el.textContent || '').replace(/\s+/g, '').toLowerCase().includes(squeezed)
    && nameMatches(el.innerText, wanted, false)
    && (!loc.exact || nameMatches(el.innerText, wanted, true));
  each((el) => {
    if (!has(el)) return;
    for (const child of el.children) if (has(child)) return;
    candidates.push(el);
  });
}
let near = [];
if ((loc.strategy === 'role' || loc.strategy === 'name') && loc.name !== null && loc.name !== undefined) {
  const named = candidates.filter((el) => nameMatches(nameOf(el), loc.name, loc.exact));
  if (options.near && !named.some(isVisible)) near = candidates.filter(isVisible).slice(0, 5).map(brief);
  candidates = named;
}
const visible = candidates.filter(isVisible);
send({ total: visible.length, matches: visible.slice(0, options.limit).map(observe), near });
"#;

/// Viewport rect of a top-level ref, without scrolling (masks of a visual assertion).
const MASK_RECT_BODY: &str = r#"
const el = resolveRef(__REF__, null);
const rect = el.getBoundingClientRect();
const offset = frameOffset(el);
send({ rect: {
  x: Math.floor(rect.left + offset.x), y: Math.floor(rect.top + offset.y),
  width: Math.ceil(rect.width) + 1, height: Math.ceil(rect.height) + 1
} });
"#;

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

/// Spec 029 (P7): the configurable baselines folder (default `<screenshots>/baselines`).
fn baselines_dir() -> PathBuf {
    nautaz_runtime::artifact_dirs::dir(nautaz_protocol::ArtifactKind::Baselines)
}

/// Failed comparisons; pruned by F47 retention (spec 029 R6), unlike the baselines.
pub(super) fn diffs_dir() -> PathBuf {
    nautaz_runtime::artifact_dirs::dir(nautaz_protocol::ArtifactKind::Screenshots)
        .join(nautaz_runtime::retention::DIFFS_SUBDIR)
}

fn private_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub(super) fn read_png(path: &Path) -> Result<CaptureImage, CommandError> {
    nautaz_runtime::cooperative::offload(|| {
        let failed = |error: &dyn std::fmt::Display| {
            CommandError::new(
                "EXPECT_BASELINE_INVALID",
                format!("baseline {} is not a readable PNG: {error}", path.display()),
            )
        };
        let file = std::fs::File::open(path).map_err(|error| failed(&error))?;
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|error| failed(&error))?;
        let mut buffer = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or_else(|| failed(&"image too large"))?
        ];
        let info = reader
            .next_frame(&mut buffer)
            .map_err(|error| failed(&error))?;
        buffer.truncate(info.buffer_size());
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => buffer,
            png::ColorType::Rgb => buffer
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => buffer
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => buffer.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            other => return Err(failed(&format!("unsupported colour type {other:?}"))),
        };
        CaptureImage::new(info.width, info.height, rgba)
    })
}

pub(super) fn write_private_png(image: &CaptureImage, path: &Path) -> Result<(), CommandError> {
    write_png(image, path)?;
    private_file(path);
    Ok(())
}

/// Visual assertion: compare a capture with `<screenshots>/baselines/<name>.png`, retrying
/// until it matches or the deadline expires; on failure write the actual and diff PNGs.
fn expect_visual(
    page: &Page,
    query: &ExpectQuery,
    cancel: &CancelContext,
) -> Result<Value, CommandError> {
    let Assertion::Screenshot {
        baseline,
        mode,
        reference,
        revision,
        clip,
        threshold,
        mask,
        update_baseline,
        ..
    } = &query.assertion
    else {
        unreachable!("visual assertion")
    };
    let started = Instant::now();
    let mode = screenshot_mode(*mode, reference.as_deref(), clip.as_ref());
    let options = DiffOptions {
        threshold: threshold.unwrap_or(nautaz_protocol::EXPECT_DEFAULT_THRESHOLD),
        ignore_antialiasing: query.ignore_antialiasing(),
    };
    let dir = baselines_dir();
    let png_path = dir.join(format!("{baseline}.png"));
    let meta_path = dir.join(format!("{baseline}.json"));
    let (dpr, user_agent, url) = {
        let surface = page.shared.lock().unwrap();
        (
            surface.state.emulation.dpr.unwrap_or(1.0),
            surface.state.emulation.user_agent.clone(),
            redact_display_url(&surface.state.url),
        )
    };
    wait_first_frame(page, FIRST_FRAME_TIMEOUT);
    if *update_baseline {
        cancel.check("expect", false)?;
        let existed = png_path.exists();
        let (image, _) =
            visual_capture(page, mode, reference.as_deref(), *revision, clip.as_ref())?;
        nautaz_runtime::retention::create_private_dir(&dir).map_err(|error| error.to_string())?;
        write_private_png(&image, &png_path)?;
        let meta = BaselineMeta {
            width: image.width,
            height: image.height,
            dpr,
            mode: mode.as_str().to_string(),
            user_agent,
            url,
            created_at_ms: unix_time_ms(),
        };
        let bytes = serde_json::to_vec_pretty(&meta).map_err(|error| error.to_string())?;
        std::fs::write(&meta_path, bytes).map_err(|error| error.to_string())?;
        private_file(&meta_path);
        return Ok(json!({
            "passed": true,
            "kind": "screenshot",
            "not": false,
            "expected": query.expected_json(false),
            "actual": {"width": image.width, "height": image.height},
            "attempts": 1,
            "elapsedMs": elapsed_ms(started),
            "navigationId": navigation_id(page),
            "baselineCreated": !existed,
            "baselineUpdated": existed,
            "baselinePath": png_path,
        }));
    }
    if !png_path.exists() {
        return Err(CommandError::new(
            "EXPECT_BASELINE_MISSING",
            format!("baseline {baseline:?} does not exist; create it with updateBaseline:true"),
        )
        .with_details(json!({"baseline": baseline, "path": png_path})));
    }
    let expected = read_png(&png_path)?;
    let meta: Option<BaselineMeta> = std::fs::read(&meta_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let with_path = |mut error: CommandError| {
        if let Some(details) = error.details.as_mut() {
            details["baselinePath"] = json!(png_path);
        }
        error
    };
    if let Some(meta) = meta.as_ref()
        && environment_mismatch(meta, dpr)
    {
        let outcome = visual_outcome(
            query,
            &VisualCheck::Environment {
                baseline_dpr: meta.dpr,
                current_dpr: dpr,
            },
        );
        return Err(with_path(expect_failure(
            query,
            &outcome,
            1,
            elapsed_ms(started),
            navigation_id(page),
            None,
        )));
    }
    let timeout = Duration::from_millis(query.timeout_ms());
    let poll = Duration::from_millis(query.effective_poll_ms());
    let mut attempts = 0u32;
    let mut last: Option<(ExpectOutcome, CaptureImage, Vec<PixelRect>)> = None;
    let mut last_probe: Option<String> = None;
    loop {
        cancel.check("expect", false)?;
        if let Some(error) = page.shared.lock().unwrap().state.renderer_crashed() {
            return Err(error);
        }
        attempts += 1;
        let captured = visual_capture(page, mode, reference.as_deref(), *revision, clip.as_ref())
            .and_then(|(image, origin)| {
                let size = (image.width, image.height);
                mask_rects(page, mask, origin, size).map(|masks| (image, masks))
            });
        match captured {
            Ok((image, masks)) => {
                let compared = nautaz_runtime::cooperative::offload(|| {
                    compare_images_with(&image, &expected, &options, &masks)
                });
                let outcome = visual_outcome(query, &VisualCheck::Compared(compared));
                if outcome.passed {
                    let mut value = expect_success(
                        query,
                        &outcome,
                        attempts,
                        elapsed_ms(started),
                        navigation_id(page),
                    );
                    value["baselinePath"] = json!(png_path);
                    return Ok(value);
                }
                last = Some((outcome, image, masks));
            }
            Err(error) if matches!(error.code.as_str(), "PROBE_FAILED" | "NO_FRAME") => {
                last_probe = Some(error.message);
            }
            Err(error) => return Err(error),
        }
        cancel.check("expect", false)?;
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            let Some((mut outcome, image, masks)) = last else {
                return Err(CommandError::new(
                    "PROBE_FAILED",
                    format!(
                        "expect could not capture the page in {attempts} attempts: {}",
                        last_probe.unwrap_or_default()
                    ),
                ));
            };
            let diffs = diffs_dir();
            nautaz_runtime::retention::create_private_dir(&diffs)
                .map_err(|error| error.to_string())?;
            let id = uuid::Uuid::new_v4();
            let actual_path = diffs.join(format!("{id}-actual.png"));
            write_private_png(&image, &actual_path)?;
            outcome.actual["actualPath"] = json!(actual_path);
            if (image.width, image.height) == (expected.width, expected.height) {
                let diff = nautaz_runtime::cooperative::offload(|| {
                    render_diff_image_with(&image, &expected, &options, &masks)
                })?;
                let diff_path = diffs.join(format!("{id}-diff.png"));
                write_private_png(&diff, &diff_path)?;
                outcome.actual["diffPath"] = json!(diff_path);
            }
            return Err(with_path(expect_failure(
                query,
                &outcome,
                attempts,
                elapsed_ms(started),
                navigation_id(page),
                last_probe.as_deref(),
            )));
        }
        crate::pump::wait_pump();
        crate::pump::pause(poll.min(timeout.saturating_sub(elapsed)));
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
            expect_visual(page, &query, &cancel)
        })?;
        if hidden {
            value["overlaysHidden"] = json!(true);
        }
        Ok(value)
    }
}
