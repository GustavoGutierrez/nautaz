//! Spec 027 (D3): restricted `evaluate` — JavaScript in an isolated world of the page,
//! behind a double key (process switch `--allow-evaluate` + per-space `policy.evaluate`).
//!
//! Spike (CEF 154): `Page.createIsolatedWorld` gives a context that shares the DOM but not
//! the page's globals (both ways); `Runtime.evaluate` with `timeout` stops a busy loop and
//! leaves the page responsive; a never-settling promise is bounded by the DevTools call
//! deadline. Cross-origin (OOPIF) frames are not in the page session: `UNSUPPORTED_FRAME`.
//! The decision, limits and the redaction of the result are pure in
//! `nautaz-protocol/src/evaluate.rs`.

use super::devtools::DevTools;
use super::*;
use nautaz_protocol::{
    EVALUATE_WORLD, EvaluateQuery, EvaluateWorld, bound_evaluate_result, evaluate_exception,
    evaluate_timeout, evaluate_world_allowed,
};

/// Margin over `timeoutMs` for the DevTools reply (a pending promise never replies).
const EVALUATE_REPLY_MARGIN: Duration = Duration::from_millis(1_000);

fn evaluate_failed(error: String) -> CommandError {
    CommandError::new("EVALUATE_FAILED", format!("DevTools: {error}"))
}

/// The DevTools frame id of the frame `f<number>`: the root of the page's frame tree for
/// `f0`, else the same-process child frame with the same URL.
fn devtools_frame_id(
    page: &Page,
    devtools: &mut DevTools,
    number: u32,
) -> Result<String, CommandError> {
    let tree = devtools
        .call("Page.getFrameTree", json!({}))
        .map_err(evaluate_failed)?;
    let root = &tree["frameTree"];
    if number == 0 {
        return root["frame"]["id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| evaluate_failed("no main frame".into()));
    }
    let entries = enumerate_frames(page);
    let entry = entries
        .iter()
        .find(|entry| entry.number == number)
        .ok_or_else(|| stale_frame(number))?;
    if entry.cross_origin {
        return Err(CommandError::new(
            "UNSUPPORTED_FRAME",
            format!(
                "frame f{number} is cross-origin (another renderer); evaluate reaches the main document and its same-origin frames"
            ),
        ));
    }
    fn find(node: &Value, url: &str) -> Option<String> {
        for child in node["childFrames"].as_array().into_iter().flatten() {
            if child["frame"]["url"].as_str() == Some(url) {
                return child["frame"]["id"].as_str().map(str::to_string);
            }
            if let Some(found) = find(child, url) {
                return Some(found);
            }
        }
        None
    }
    find(root, &entry.url).ok_or_else(|| {
        CommandError::new(
            "UNSUPPORTED_FRAME",
            format!(
                "frame f{number} is not reachable from the page session (out-of-process frame)"
            ),
        )
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl Engine {
    pub(super) fn execute_evaluate(&mut self, query: EvaluateQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        {
            let mut surface = page.shared.lock().unwrap();
            surface
                .state
                .check_lease(query.lease.as_deref(), unix_time_ms())?;
            // The double key (triple for the main world, spec 033), before anything reaches
            // the page.
            evaluate_world_allowed(
                self.evaluate_switches,
                surface.state.policies.evaluate,
                query.world(),
            )?;
            if let Some(error) = surface.state.renderer_crashed() {
                return Err(error);
            }
            if let Some(dialog) = &surface.state.dialog {
                return Err(CommandError::dialog_open(&dialog.kind));
            }
        }
        let number = query.frame_number()?;
        let timeout_ms = query.timeout_ms();
        let started = Instant::now();
        let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
        let world = query.world();
        let mut params = json!({
            "expression": query.source(),
            "returnByValue": true,
            "awaitPromise": true,
            "userGesture": false,
            "timeout": timeout_ms,
            "silent": true,
        });
        if world == EvaluateWorld::Isolated {
            let frame_id = devtools_frame_id(page, &mut devtools, number)?;
            let isolated = devtools
                .call(
                    "Page.createIsolatedWorld",
                    json!({"frameId": frame_id, "worldName": EVALUATE_WORLD, "grantUniveralAccess": false}),
                )
                .map_err(evaluate_failed)?;
            params["contextId"] = isolated["executionContextId"]
                .as_i64()
                .map(Value::from)
                .ok_or_else(|| evaluate_failed("no isolated context".into()))?;
        }
        // Spec 033 (R4): without contextId, Runtime.evaluate runs in the main world of the
        // page's top document (frame f0 only, validated by the query).
        let reply = devtools.call_for(
            "Runtime.evaluate",
            params,
            Duration::from_millis(timeout_ms) + EVALUATE_REPLY_MARGIN,
        );
        let (secrets, navigation_id) = {
            let surface = page.shared.lock().unwrap();
            (surface.state.secrets.clone(), surface.state.navigation_id)
        };
        let reply = match reply {
            Ok(reply) => reply,
            // A terminated script answers "Internal error" (CEF 154) at the deadline.
            Err(error)
                if error.contains("timed out")
                    || error.contains("terminated")
                    || started.elapsed() >= Duration::from_millis(timeout_ms) =>
            {
                return Err(evaluate_timeout(timeout_ms));
            }
            Err(error) => return Err(evaluate_failed(error)),
        };
        if let Some(details) = reply.get("exceptionDetails") {
            let description = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or_default();
            if description.contains("Execution was terminated") {
                return Err(evaluate_timeout(timeout_ms));
            }
            return Err(evaluate_exception(description, &secrets));
        }
        let result = &reply["result"];
        let kind = result["type"].as_str().unwrap_or("undefined").to_string();
        let value = result.get("value").cloned().unwrap_or(Value::Null);
        let (value, bytes) = bound_evaluate_result(value, query.max_result_bytes(), &secrets)?;
        let serialized = serde_json::to_vec(&value).unwrap_or_default();
        Ok(json!({
            "result": value,
            "type": kind,
            "bytes": bytes,
            "sha256": sha256_hex(&serialized),
            "world": world.as_str(),
            "frame": frame_id_label(number),
            "navigationId": navigation_id,
            "durationMs": started.elapsed().as_millis() as u64,
        }))
    }
}

fn frame_id_label(number: u32) -> String {
    frame_id(number)
}
