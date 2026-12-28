//! Spec 024: `find` — refs of the elements a locator matches. DOM mode runs its own small
//! probe (no Canopy runtime, nothing drawn, no DOM mutation); AX mode filters the same
//! accessibility trees as `snapshot mode:"ax"` with the pure name matching of
//! `nautaz_protocol::name_matches` (the probe's `nameMatches` mirrors it). Read-only: no
//! lease, no effects.

use super::ax::{ax_node, fetch_ax_trees, map_ax_candidates, open_session, release};
use super::devtools::DevTools;
use super::{CommandError, FIND_PROBE_BODY, Page, probe_error, run_probe};
use cef::ImplBrowser;
use nautaz_protocol::{
    ActAction, AxFilter, Command, DragPoint, FIND_SCAN_CAP, FindElementsQuery, FindMatch, Locator,
    LocatorStrategy, SnapshotMode, build_find_result, choose_locator_target, collect_ax_candidates,
    find_probe_options, locator_candidates, name_matches, near_locator, parse_find_probe,
};
use serde_json::{Value, json};
use std::time::Duration;

pub(super) fn take_find(page: &Page, query: &FindElementsQuery) -> Result<Value, CommandError> {
    query.validate()?;
    let (matches, scan_truncated, revision) = run_find(page, query)?;
    let mut result = build_find_result(matches, query, scan_truncated);
    result["revision"] = json!(revision);
    result["navigationId"] = json!(page.shared.lock().unwrap().state.navigation_id);
    // Spec 041 R3: an exact name that matches nothing lists the elements whose name
    // contains it (case-insensitive), e.g. "add Create new universe" (an icon ligature in
    // the accessible name) for "Create new universe". Matching itself stays exact.
    if result["total"] == json!(0)
        && let Some(near) = near_locator(&query.locator)
    {
        let relaxed = FindElementsQuery {
            locator: near,
            ..query.clone()
        };
        if let Ok((found, _, _)) = run_find(page, &relaxed) {
            let kept: Vec<FindMatch> = found
                .into_iter()
                .filter(|found| query.include_hidden || found.visible)
                .collect();
            if !kept.is_empty() {
                result["near"] = locator_candidates(&kept);
                result["nearRule"] = json!(
                    "name contains the text, case-insensitive; pass exact:false to match them"
                );
            }
        }
    }
    Ok(result)
}

fn run_find(page: &Page, query: &FindElementsQuery) -> Result<Found, CommandError> {
    match query.effective_mode() {
        SnapshotMode::Dom => find_dom(page, query),
        SnapshotMode::Ax => {
            let mut tools = open_session(page)?;
            let result = find_ax(page, &mut tools, query);
            release(&mut tools);
            result
        }
    }
}

/// Spec 041 R3: the ref of the one visible element `locator` matches (DOM probe, shadow
/// roots and same-origin iframes included). No match → `ELEMENT_NOT_FOUND` with `near`
/// candidates when the name was exact; several → `AMBIGUOUS_ELEMENT`.
pub(super) fn locate_target(page: &Page, locator: &Locator) -> Result<String, CommandError> {
    let query = |locator: &Locator| FindElementsQuery {
        space: String::new(),
        locator: locator.clone(),
        mode: SnapshotMode::Dom,
        limit: 1,
        include_hidden: true,
        as_var: None,
    };
    let (matches, _, _) = scan_dom(page, &query(locator), true)?;
    match choose_locator_target(matches, locator) {
        Ok(found) => Ok(found.reference),
        Err(error) if error.code == "ELEMENT_NOT_FOUND" => {
            let near = near_locator(locator)
                .and_then(|near| scan_dom(page, &query(&near), true).ok())
                .map(|(found, _, _)| {
                    found
                        .into_iter()
                        .filter(|found| found.visible)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if near.is_empty() {
                Err(error)
            } else {
                Err(error.with_details(json!({
                    "near": locator_candidates(&near),
                    "nearRule": "name contains the text, case-insensitive; pass exact:false to match them",
                })))
            }
        }
        Err(error) => Err(error),
    }
}

fn locate_into(
    page: &Page,
    locator: &mut Option<Locator>,
    reference: &mut Option<String>,
) -> Result<(), CommandError> {
    if let Some(found) = locator.take() {
        *reference = Some(locate_target(page, &found)?);
    }
    Ok(())
}

/// Spec 041 R3: rewrite the `locator` of a pointer command (click, hover, scrollTo, drag
/// endpoints) into the `ref` it resolves to, so the command then runs the usual ref path
/// (scroll into view, hit-test, `TARGET_OBSCURED`, the `target` in the result).
pub(super) fn resolve_pointer_locators(
    page: &Page,
    mut command: Command,
) -> Result<Command, CommandError> {
    match &mut command {
        Command::Click {
            locator, reference, ..
        }
        | Command::Hover {
            locator, reference, ..
        }
        | Command::ScrollTo {
            locator, reference, ..
        } => locate_into(page, locator, reference)?,
        Command::Drag { from, to, .. } => {
            for point in [from, to] {
                let DragPoint {
                    locator, reference, ..
                } = point;
                if let Some(found) = locator.take() {
                    *reference = Some(locate_target(page, &found)?);
                }
            }
        }
        _ => {}
    }
    Ok(command)
}

/// Spec 041 R3: the same for the `click` action of `act`.
pub(super) fn resolve_act_locator(
    page: &Page,
    mut action: ActAction,
) -> Result<ActAction, CommandError> {
    if let ActAction::Click {
        locator, reference, ..
    } = &mut action
    {
        locate_into(page, locator, reference)?;
    }
    Ok(action)
}

type Found = (Vec<FindMatch>, bool, u64);

fn find_dom(page: &Page, query: &FindElementsQuery) -> Result<Found, CommandError> {
    scan_dom(page, query, true)
}

/// Spec 030 R5: the DOM matching of `find` (up to [`FIND_SCAN_CAP`] matches, hidden ones
/// included), shared with Canopy `find`. `deep:false` stays in the top document (no
/// shadow roots, no iframes).
pub(super) fn scan_dom(
    page: &Page,
    query: &FindElementsQuery,
    deep: bool,
) -> Result<Found, CommandError> {
    let options = find_probe_options(&query.locator, FIND_SCAN_CAP, deep)?;
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let body = FIND_PROBE_BODY.replace("__OPTIONS__", &options.to_string());
    let value = run_probe(&page.shared, &frame, &body, Duration::from_secs(10))?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    parse_find_probe(&value)
}

fn find_ax(
    page: &Page,
    tools: &mut DevTools,
    query: &FindElementsQuery,
) -> Result<Found, CommandError> {
    let trees = fetch_ax_trees(page, tools)?;
    let kind = query.locator.strategy()?;
    let filter = AxFilter {
        role: match kind {
            LocatorStrategy::Role { role, .. } => Some(role.trim()),
            _ => None,
        },
        max_depth: u32::MAX,
        excluded: &trees.excluded,
        ..Default::default()
    };
    let candidates: Vec<_> = collect_ax_candidates(&trees.main, &trees.frames, &filter)
        .candidates
        .into_iter()
        .filter(|candidate| match kind {
            LocatorStrategy::Role {
                name: Some(name),
                exact,
                ..
            }
            | LocatorStrategy::Name { name, exact } => name_matches(&candidate.name, name, exact),
            LocatorStrategy::Text { text, exact } => name_matches(&candidate.name, text, exact),
            _ => true,
        })
        .collect();
    let scan_truncated = candidates.len() > FIND_SCAN_CAP;
    let window = &candidates[..candidates.len().min(FIND_SCAN_CAP)];
    let (mapped, revision) = map_ax_candidates(page, tools, window, false, 1)?;
    let (width, height) = {
        let viewport = &page.shared.lock().unwrap().state.viewport;
        (viewport.width as i32, viewport.height as i32)
    };
    let matches = window
        .iter()
        .zip(mapped)
        .filter_map(|(candidate, mapped)| {
            let node = ax_node(mapped?, candidate)?;
            let rect = node.rect;
            let in_viewport = node.visible
                && rect.x < width
                && rect.y < height
                && rect.x + rect.width > 0
                && rect.y + rect.height > 0;
            Some(FindMatch {
                reference: node.reference,
                role: node.role,
                name: node.name,
                rect,
                visible: node.visible,
                in_viewport,
                states: node.states,
                frame: node.frame,
            })
        })
        .collect();
    Ok((matches, scan_truncated, revision))
}
