//! Spec 049: Canopy for agents — `diagnose`, `spacing`, `cascade`, `reference`, locators
//! (role/name/text) on every element action and the capture in the same call. The page
//! runtime measures; the verdicts are the pure logic of `nautaz-protocol`.

use super::super::devtools::{DEVTOOLS_ID_BASE, DevTools};
use super::super::find::locate_target;
use super::super::{CommandError, Engine, Page, capture_frame};
use super::{rect, run_canopy_probe, target_json};
use nautaz_protocol::{
    AlignAxis, CanopyElements, CanopyQuery, CanopyRequest, CanopyShot, CanopyTarget, CaptureClip,
    CaptureImage, CaptureMode, CascadeInput, CascadeProperty, CascadeSheet, Command, DiagnoseFacts,
    DiffOptions, FindQuery, REFERENCE_CELL_PX, ReferenceLayer, ReferenceOverlay, SpacingItem,
    base64_encode, cascade_report, check_changes, diagnose_check, diagnose_report, diff_mask_with,
    diff_regions, downscale_image, redact_url, reference_fit, render_diff_image_with,
    resolve_upload_files, spacing_check, spacing_report,
};
use nautaz_runtime::visual::{diffs_dir, read_png, write_private_png};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Largest side of a reference image (a 3× mockup of the largest viewport and then some).
const MAX_REFERENCE_SIDE: u32 = 12_000;

/// Spec 049 R06: what to do next, attached to the errors an agent can act on.
pub(super) fn with_hint(error: CommandError) -> CommandError {
    let hint = match error.code.as_str() {
        "NO_MATCH" | "ELEMENT_NOT_FOUND" => {
            "nothing matches: run canopy find (or snapshot) to see what exists; role/name/text only resolve visible elements"
        }
        "AMBIGUOUS_ELEMENT" => {
            "several elements match: use the ref of one of the candidates, add name, or narrow the selector"
        }
        "STALE_REFERENCE" => {
            "the element is gone or the document changed: take a new snapshot, or address it by selector/role/text"
        }
        "INVALID_SELECTOR" => "not a valid CSS selector: check quotes and escapes",
        "OUT_OF_VIEWPORT" => "scroll the element into view first (scrollTo with its ref)",
        _ => return error,
    };
    let mut details = error.details.clone().unwrap_or_else(|| json!({}));
    if !details.is_object() || details.get("hint").is_some() {
        return error;
    }
    details["hint"] = json!(hint);
    error.with_details(details)
}

fn png_bytes(image: &CaptureImage) -> Result<Vec<u8>, CommandError> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .map_err(|error| error.to_string())?
            .write_image_data(&image.rgba)
            .map_err(|error| error.to_string())?;
    }
    Ok(bytes)
}

fn top_left(image: CaptureImage, width: u32, height: u32) -> Result<CaptureImage, CommandError> {
    if (image.width, image.height) == (width, height) {
        return Ok(image);
    }
    image.crop(&CaptureClip {
        x: 0,
        y: 0,
        width,
        height,
    })
}

fn no_match(action: &str) -> CommandError {
    CommandError::new(
        "NO_MATCH",
        format!("{action}: nothing matches the given element"),
    )
}

/// The stylesheets DevTools announced while `CSS.enable` ran.
fn sheets_of(events: Vec<Vec<u8>>) -> BTreeMap<String, CascadeSheet> {
    let mut sheets = BTreeMap::new();
    for event in events {
        let Ok(value) = serde_json::from_slice::<Value>(&event) else {
            continue;
        };
        let header = &value["params"]["header"];
        let Some(id) = header["styleSheetId"].as_str() else {
            continue;
        };
        let inline = header["isInline"] == json!(true);
        sheets.insert(
            id.to_string(),
            CascadeSheet {
                url: header["sourceURL"]
                    .as_str()
                    .filter(|url| !url.is_empty() && !inline)
                    .map(str::to_string),
                inline,
                start_line: header["startLine"].as_u64().unwrap_or(0) as u32,
            },
        );
    }
    sheets
}

/// `CSS.getMatchedStylesForNode` of the runtime's `cascadeTarget`, plus the stylesheets.
fn matched_styles(
    page: &Page,
    first_id: i32,
) -> Result<(Value, BTreeMap<String, CascadeSheet>), String> {
    let mut tools = DevTools::open(&page.browser, first_id)?;
    tools.capture_events("CSS.styleSheetAdded");
    let group = "nautaz-canopy-cascade";
    let result = (|| {
        tools.call("DOM.getDocument", json!({"depth": 0}))?;
        let evaluated = tools.call(
            "Runtime.evaluate",
            json!({
                "expression": "window.__nautazCanopy && window.__nautazCanopy.cascadeTarget",
                "objectGroup": group,
                "returnByValue": false,
            }),
        )?;
        let object_id = evaluated["result"]["objectId"]
            .as_str()
            .ok_or("the cascade target is gone")?
            .to_string();
        let node = tools.call("DOM.requestNode", json!({"objectId": object_id}))?;
        let node_id = node["nodeId"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or("DOM.requestNode returned no node")?;
        tools.call("CSS.enable", json!({}))?;
        tools.call("CSS.getMatchedStylesForNode", json!({"nodeId": node_id}))
    })();
    let sheets = sheets_of(tools.take_events());
    let _ = tools.call("Runtime.releaseObjectGroup", json!({"objectGroup": group}));
    let _ = tools.call("CSS.disable", json!({}));
    let _ = tools.call("DOM.disable", json!({}));
    result.map(|matched| (matched, sheets))
}

impl Engine {
    fn locate(&self, space: &str, query: &FindQuery) -> Result<CanopyTarget, CommandError> {
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let reference = locate_target(page, &query.core_locator())?;
        Ok(CanopyTarget::Ref {
            reference,
            revision: None,
        })
    }

    /// Spec 049 R06: turn every role/name/text target into the ref of its one visible
    /// match (`ELEMENT_NOT_FOUND` with `near`, `AMBIGUOUS_ELEMENT` with the candidates).
    pub(super) fn canopy_resolve(
        &self,
        space: &str,
        mut request: CanopyRequest,
    ) -> Result<CanopyRequest, CommandError> {
        let resolve = |target: &mut CanopyTarget| -> Result<(), CommandError> {
            if let CanopyTarget::Query(query) = target {
                *target = self.locate(space, query)?;
            }
            Ok(())
        };
        match &mut request {
            CanopyRequest::Inspect { target, .. }
            | CanopyRequest::Color { target, .. }
            | CanopyRequest::Font { target }
            | CanopyRequest::CssGrid { target }
            | CanopyRequest::Cascade { target, .. } => resolve(target)?,
            CanopyRequest::Measure { from, to, .. } => {
                resolve(from)?;
                resolve(to)?;
            }
            CanopyRequest::DrawAdd(spec) => {
                if let Some(query) = spec.query.take() {
                    let CanopyTarget::Ref { reference, .. } = self.locate(space, &query)? else {
                        unreachable!("locate returns a ref")
                    };
                    spec.reference = Some(reference);
                }
            }
            CanopyRequest::AnnotateAdd { items, .. } => {
                for item in items {
                    resolve(&mut item.target)?;
                }
            }
            _ => {}
        }
        Ok(request)
    }

    /// Spec 049 R06: the capture asked with `screenshot`, taken after the action settled.
    pub(super) fn canopy_shot(
        &mut self,
        space: &str,
        shot: CanopyShot,
    ) -> Result<Value, CommandError> {
        self.execute_inner(Command::Screenshot {
            space: space.to_string(),
            mode: match shot {
                CanopyShot::Viewport => CaptureMode::Viewport,
                CanopyShot::FullPage => CaptureMode::FullPage,
            },
            reference: None,
            revision: None,
            clip: None,
            cursor: false,
            format: "png".to_string(),
            min_generation: None,
            hide_overlays: false,
        })
    }

    /// Spec 049 R05: `against` compares with a saved read, `save` keeps this one.
    fn canopy_check(
        &mut self,
        space: &str,
        report: &mut Value,
        record: nautaz_protocol::CheckRecord,
        save: &Option<String>,
        against: &Option<String>,
    ) -> Result<(), CommandError> {
        let entry = self.canopy_entry(space);
        if let Some(name) = against {
            let mut changes = check_changes(entry.checks.get(name)?, &record);
            changes["against"] = json!(name);
            report["changes"] = changes;
        }
        if let Some(name) = save {
            entry.checks.save(name, record);
            report["saved"] = json!(name);
        }
        Ok(())
    }

    pub(super) fn canopy_diagnose(
        &mut self,
        space: &str,
        request: &CanopyRequest,
    ) -> Result<Value, CommandError> {
        let CanopyRequest::Diagnose {
            elements,
            limit,
            highlight,
            save,
            against,
        } = request
        else {
            unreachable!("diagnose dispatch")
        };
        let (targets, total, scan_truncated) =
            self.canopy_element_targets(space, elements, true)?;
        if targets.is_empty() {
            return Err(no_match("diagnose"));
        }
        let strict = matches!(elements, CanopyElements::Ref { .. });
        let value = self.canopy_probe(
            space,
            json!({"op":"diagnoseFacts","targets":targets,"limit":limit,"strict":strict}),
        )?;
        let raw = value["facts"].as_array().cloned().unwrap_or_default();
        let facts: Vec<DiagnoseFacts> = raw
            .iter()
            .map(|item| serde_json::from_value(item.clone()))
            .collect::<Result<_, _>>()
            .map_err(|error| format!("canopy diagnose: unreadable facts: {error}"))?;
        let mut report = diagnose_report(&facts, total, total > facts.len() || scan_truncated);
        if let Some(entries) = report["elements"].as_array_mut() {
            for (entry, item) in entries.iter_mut().zip(&raw) {
                for key in ["hitTest", "inShadow", "inFrame"] {
                    if !item[key].is_null() {
                        entry[key] = item[key].clone();
                    }
                }
            }
        }
        if *highlight {
            let items: Vec<Value> = report["elements"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|element| element["issues"].as_array().is_some_and(|i| !i.is_empty()))
                .map(|element| {
                    let issues = element["issues"].as_array().cloned().unwrap_or_default();
                    let codes: Vec<&str> =
                        issues.iter().filter_map(|i| i["code"].as_str()).collect();
                    let related: Vec<Value> = issues
                        .iter()
                        .filter_map(|issue| match issue["code"].as_str()? {
                            "clipped" => Some(json!({
                                "selector": issue["by"],
                                "text": format!("overflow:{}", issue["overflow"].as_str().unwrap_or("hidden")),
                            })),
                            "overlapped" => Some(json!({
                                "ref": issue["byRef"], "selector": issue["by"], "text": "covers it",
                            })),
                            _ => None,
                        })
                        .collect();
                    json!({
                        "ref": element["ref"],
                        "text": codes.join(" · "),
                        "error": issues.iter().any(|i| i["severity"] == json!("error")),
                        "related": related,
                    })
                })
                .collect();
            if !items.is_empty() {
                self.canopy_draw_probe(space, json!({"op":"drawDiagnose","items":items}))?;
                self.canopy_entry(space).state.note_marks();
            }
            report["highlighted"] = json!(items.len());
        }
        let record = diagnose_check(&report);
        self.canopy_check(space, &mut report, record, save, against)?;
        Ok(json!({"diagnose": report}))
    }

    pub(super) fn canopy_spacing(
        &mut self,
        space: &str,
        request: &CanopyRequest,
    ) -> Result<Value, CommandError> {
        let CanopyRequest::Spacing {
            elements,
            axis,
            tolerance,
            limit,
            draw,
            save,
            against,
        } = request
        else {
            unreachable!("spacing dispatch")
        };
        let (targets, _, scan_truncated) = self.canopy_element_targets(space, elements, false)?;
        if targets.is_empty() {
            return Err(no_match("spacing"));
        }
        let strict = matches!(elements, CanopyElements::Ref { .. });
        let value = self.canopy_probe(
            space,
            json!({"op":"spacingFacts","targets":targets,"limit":limit,"strict":strict}),
        )?;
        let raw = value["items"].as_array().cloned().unwrap_or_default();
        let items: Vec<SpacingItem> = raw
            .iter()
            .map(|item| SpacingItem {
                reference: item["ref"].as_str().map(str::to_string),
                selector: item["selector"].as_str().unwrap_or_default().to_string(),
                rect: rect(&item["rect"]),
            })
            .collect();
        let container = &value["container"];
        let container_rect = container["rect"]
            .is_object()
            .then(|| rect(&container["rect"]));
        let axis: Option<AlignAxis> = *axis;
        let mut report = spacing_report(&items, axis, *tolerance, container_rect);
        let segments = report
            .as_object_mut()
            .and_then(|object| object.remove("segments"))
            .unwrap_or_default();
        report["set"] = value["mode"].clone();
        report["total"] = value["total"].clone();
        report["truncated"] =
            json!(value["truncated"].as_bool().unwrap_or(false) || scan_truncated);
        if container.is_object() {
            let mut entry = Map::new();
            for key in ["selector", "ref", "display", "direction", "gap"] {
                if !container[key].is_null() {
                    entry.insert(key.to_string(), container[key].clone());
                }
            }
            report["container"] = Value::Object(entry);
        }
        if items.len() < 2 {
            report["note"] = json!(
                "fewer than two items: pass a container (its children are measured) or a selector that matches the siblings"
            );
        }
        if *draw && !items.is_empty() {
            let edge = report["alignment"]["edge"].clone();
            let flags: Vec<Value> = report["alignment"]["outliers"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|outlier| {
                    let delta = outlier["delta"].as_f64().unwrap_or(0.0);
                    json!({"index": outlier["index"], "text": nautaz_protocol::canopy_offset_label(delta),
                           "edge": edge, "delta": delta})
                })
                .collect();
            let refs: Vec<Value> = raw.iter().map(|item| item["ref"].clone()).collect();
            self.canopy_draw_probe(
                space,
                json!({"op":"drawSpacing","refs":refs,"segments":segments,"flags":flags,"axis":report["axis"]}),
            )?;
            self.canopy_entry(space).state.note_marks();
            report["drawn"] = json!(true);
        }
        let record = spacing_check(&report);
        self.canopy_check(space, &mut report, record, save, against)?;
        Ok(json!({"spacing": report}))
    }

    pub(super) fn canopy_cascade(
        &mut self,
        space: &str,
        target: &CanopyTarget,
        properties: &[CascadeProperty],
    ) -> Result<Value, CommandError> {
        let longhands: Vec<&String> = properties.iter().flat_map(|p| &p.longhands).collect();
        let value = self.canopy_probe(
            space,
            json!({"op":"cascadeTarget","target":target_json(target),"properties":longhands}),
        )?;
        let first_id = {
            let entry = self.canopy_entry(space);
            entry.devtools_ids += 100;
            DEVTOOLS_ID_BASE + entry.devtools_ids
        };
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let matched = matched_styles(page, first_id);
        let _ = run_canopy_probe(page, json!({"op":"cascadeClear"}));
        let (matched, sheets) = matched.map_err(|error| {
            CommandError::new(
                "CASCADE_UNAVAILABLE",
                format!("DevTools could not read the matched styles: {error}"),
            )
        })?;
        let computed: Map<String, Value> =
            serde_json::from_value(value["computed"].clone()).unwrap_or_default();
        let ancestors: Vec<String> =
            serde_json::from_value(value["ancestors"].clone()).unwrap_or_default();
        let element = value["element"]["selector"].as_str().unwrap_or_default();
        let mut report = cascade_report(
            &CascadeInput {
                matched: &matched,
                computed: &computed,
                sheets: &sheets,
                element,
                ancestors: &ancestors,
            },
            properties,
        );
        report["ref"] = value["element"]["ref"].clone();
        report["source"] = json!("DevTools CSS.getMatchedStylesForNode");
        Ok(json!({"cascade": report}))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn canopy_reference(
        &mut self,
        space: &str,
        file: &str,
        overlay: ReferenceOverlay,
        opacity: f64,
        threshold: f64,
        limit: u32,
        draw: bool,
    ) -> Result<Value, CommandError> {
        let root = {
            let page = self.pages.get(space).ok_or("Unknown space")?;
            page.shared.lock().unwrap().uploads_root.clone()
        };
        let path = resolve_upload_files(
            &root,
            &[file.to_string()],
            nautaz_runtime::artifact_dirs::upload_limits(),
        )?
        .remove(0);
        let invalid = |message: String| CommandError::new("REFERENCE_INVALID", message);
        let reference = read_png(&path).map_err(|error| {
            invalid(format!(
                "reference {file:?} is not a readable PNG: {}",
                error.message
            ))
        })?;
        if reference.width > MAX_REFERENCE_SIDE || reference.height > MAX_REFERENCE_SIDE {
            return Err(invalid(format!(
                "reference {file:?} is {}x{}; the limit is {MAX_REFERENCE_SIDE} px per side",
                reference.width, reference.height
            )));
        }
        let (capture, _) = self.with_overlays_hidden(space, |engine| {
            let page = engine.pages.get(space).ok_or("Unknown space")?;
            capture_frame(page, None).map(|(image, _)| image)
        })?;
        let original = (reference.width, reference.height);
        let fit = reference_fit(original, (capture.width, capture.height));
        let reference = top_left(
            downscale_image(&reference, fit.scale)?,
            fit.width,
            fit.height,
        )?;
        let capture_size = (capture.width, capture.height);
        let capture = top_left(capture, fit.width, fit.height)?;
        let options = DiffOptions {
            threshold,
            ignore_antialiasing: true,
        };
        let mask = diff_mask_with(&capture, &reference, &options, &[])?;
        let different = mask.iter().filter(|different| **different).count();
        let (regions, regions_total) = diff_regions(
            &mask,
            fit.width,
            fit.height,
            REFERENCE_CELL_PX,
            limit as usize,
        );
        let device: Vec<Value> = regions
            .iter()
            .map(|r| json!({"x": r.x, "y": r.y, "width": r.width, "height": r.height}))
            .collect();
        let located = self.canopy_probe(
            space,
            json!({"op":"regionElements","regions":device,"frameWidth":capture_size.0}),
        )?;
        let scale = located["scale"]
            .as_f64()
            .filter(|k| *k > 0.0)
            .unwrap_or(1.0);
        let listed: Vec<Value> = regions
            .iter()
            .zip(located["regions"].as_array().into_iter().flatten())
            .enumerate()
            .map(|(index, (region, found))| {
                let mut entry =
                    json!({"n": index + 1, "rect": found["rect"], "pixels": region.pixels});
                if found["element"].is_object() {
                    entry["element"] = found["element"].clone();
                }
                entry
            })
            .collect();
        let total_pixels = (fit.width as u64 * fit.height as u64).max(1);
        let mut report = json!({
            "file": file,
            "match": different == 0,
            "differentPixels": different,
            "ratio": (different as f64 / total_pixels as f64 * 1e6).round() / 1e6,
            "threshold": threshold,
            "compared": {"width": fit.width, "height": fit.height, "referenceScale": fit.scale,
                         "devicePixelRatio": scale, "area": "viewport, top-left aligned"},
            "regions": listed,
            "regionsTotal": regions_total,
            "truncated": regions_total > regions.len(),
            "coordinates": "document",
        });
        if fit.size_mismatch {
            report["sizeMismatch"] = json!({
                "reference": [original.0, original.1],
                "capture": [capture_size.0, capture_size.1],
                "note": "sizes differ and are not a 1×/2×/3× pair: only the common top-left area was compared; set the viewport to the mockup size for a full comparison",
            });
        }
        if different > 0 {
            let dir = diffs_dir();
            nautaz_runtime::retention::create_private_dir(&dir)
                .map_err(|error| error.to_string())?;
            let diff_path = dir.join(format!("reference-{}.png", uuid::Uuid::new_v4()));
            write_private_png(
                &render_diff_image_with(&capture, &reference, &options, &[])?,
                &diff_path,
            )?;
            report["diffPath"] = json!(diff_path);
        }
        if draw && !listed.is_empty() {
            let rects: Vec<Value> = listed.iter().map(|entry| entry["rect"].clone()).collect();
            self.canopy_draw_probe(space, json!({"op":"drawRegions","regions":rects}))?;
            self.canopy_entry(space).state.note_marks();
            report["drawn"] = json!(listed.len());
        }
        if overlay != ReferenceOverlay::Off {
            let image = match overlay {
                ReferenceOverlay::Onion => reference,
                _ => {
                    let measure = nautaz_theme::CANOPY_OVERLAY.measure;
                    let ink = [measure.r, measure.g, measure.b];
                    let rgba: Vec<u8> = mask
                        .iter()
                        .flat_map(|different| match different {
                            true => [ink[0], ink[1], ink[2], 255],
                            false => [0; 4],
                        })
                        .collect();
                    CaptureImage::new(fit.width, fit.height, rgba)?
                }
            };
            let key = {
                let entry = self.canopy_entry(space);
                entry.reference_key += 1;
                entry.reference_key
            };
            self.canopy_probe(
                space,
                json!({
                    "op": "referenceSet", "key": key, "png": base64_encode(&png_bytes(&image)?),
                    "width": fit.width as f64 / scale, "height": fit.height as f64 / scale,
                }),
            )?;
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let state = self.canopy_probe(space, json!({"op":"referenceState"}))?;
                if state["ready"] == json!(true) {
                    break;
                }
                if let Some(error) = state["failure"].as_str() {
                    return Err(CommandError::new(
                        "REFERENCE_OVERLAY_FAILED",
                        format!("the page could not decode the overlay image: {error}"),
                    ));
                }
                if Instant::now() >= deadline {
                    return Err(CommandError::new(
                        "REFERENCE_OVERLAY_FAILED",
                        "the page did not decode the overlay image in time",
                    ));
                }
                crate::pump::pause(Duration::from_millis(15));
            }
            self.canopy_entry(space)
                .state
                .set_reference(Some(ReferenceLayer {
                    file: redact_url(file),
                    overlay,
                    opacity,
                    key,
                }));
            self.canopy_render(space)?;
            report["overlay"] = json!({"mode": overlay, "opacity": opacity});
        }
        Ok(json!({"reference": report}))
    }

    /// Shared tail of `execute_canopy`: the capture of `screenshot`.
    pub(super) fn canopy_finish(
        &mut self,
        query: &CanopyQuery,
        result: &mut Value,
    ) -> Result<(), CommandError> {
        if let Some(shot) = query.shot()? {
            result["screenshot"] = self.canopy_shot(&query.space, shot)?;
        }
        Ok(())
    }
}
