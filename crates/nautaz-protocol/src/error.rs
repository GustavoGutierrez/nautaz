use super::*;

use serde::Serialize;
use serde_json::Value;

pub fn unix_time_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Typed command failure. `code` is stable protocol surface; `message` is for humans.
/// Plain `String` failures convert to `COMMAND_ERROR` so existing messages stay unchanged.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CommandError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}
impl CommandError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: None,
        }
    }
    pub fn use_press(character: char) -> Self {
        Self::new(
            "USE_PRESS",
            format!(
                "Control character U+{:04X} cannot be inserted by type; use press",
                character as u32
            ),
        )
    }
    pub fn invalid_key(key: &str) -> Self {
        Self::new("INVALID_KEY", format!("Unknown key or chord: {key:?}"))
    }
    pub fn no_target(x: i32, y: i32) -> Self {
        Self::new(
            "NO_TARGET",
            format!("No actionable element at viewport point ({x}, {y})"),
        )
    }
    pub fn no_focus() -> Self {
        Self::new("NO_FOCUS", "No editable focused element")
    }
    pub fn probe_failed(message: impl Into<String>) -> Self {
        Self::new(
            "PROBE_FAILED",
            format!("Target/focus probe failed: {}", message.into()),
        )
    }
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new("INVALID_ARGUMENT", message.into())
    }
    pub fn unsupported_condition(message: impl Into<String>) -> Self {
        Self::new("UNSUPPORTED_CONDITION", message.into())
    }
    pub fn wait_timeout(elapsed_ms: u64, timeout_ms: u64) -> Self {
        Self::new(
            "WAIT_TIMEOUT",
            format!("Wait timed out after {elapsed_ms} ms (timeout {timeout_ms} ms)"),
        )
    }
    pub fn act_timeout(elapsed_ms: u64, timeout_ms: u64) -> Self {
        Self::new(
            "ACT_TIMEOUT",
            format!("Act timed out after {elapsed_ms} ms (timeout {timeout_ms} ms)"),
        )
    }
    pub fn stale_reference(reference: &str, requested: u64, current: u64) -> Self {
        Self::new(
            "STALE_REFERENCE",
            format!(
                "Reference {reference} is stale: requested revision {requested}, current snapshot revision {current}"
            ),
        )
    }
    pub fn unsupported_action(message: impl Into<String>) -> Self {
        Self::new("UNSUPPORTED_ACTION", message.into())
    }
    pub fn invalid_target(message: impl Into<String>) -> Self {
        Self::new("INVALID_TARGET", message.into())
    }
    pub fn option_not_found(message: impl Into<String>) -> Self {
        Self::new("OPTION_NOT_FOUND", message.into())
    }
    pub fn lease_required() -> Self {
        Self::new(
            "LEASE_REQUIRED",
            "Space is claimed; provide the active lease token",
        )
    }
    pub fn lease_mismatch() -> Self {
        Self::new(
            "LEASE_MISMATCH",
            "Lease token does not match the active lease",
        )
    }
    pub fn lease_busy(owner: &str) -> Self {
        Self::new(
            "LEASE_BUSY",
            format!("Space already claimed by owner {owner:?}"),
        )
    }
    pub fn plan_timeout(elapsed_ms: u64, deadline_ms: u64) -> Self {
        Self::new(
            "PLAN_TIMEOUT",
            format!("Plan exceeded its {deadline_ms} ms deadline (elapsed {elapsed_ms} ms)"),
        )
    }
    pub fn plan_variable_missing(name: &str) -> Self {
        Self::new(
            "PLAN_VARIABLE_MISSING",
            format!("Plan variable {name:?} is not defined"),
        )
    }
    pub fn plan_variable_too_large(name: &str, bytes: usize) -> Self {
        Self::new(
            "PLAN_VARIABLE_TOO_LARGE",
            format!(
                "Plan variable {name:?} result is {bytes} bytes; max {MAX_PLAN_VARIABLE_BYTES}"
            ),
        )
    }
    pub fn capture_too_large(width: u32, height: u32) -> Self {
        Self::new(
            "CAPTURE_TOO_LARGE",
            format!(
                "Capture dimensions {width}x{height} exceed the {MAX_CAPTURE_SIDE}-px side or {MAX_CAPTURE_PIXELS}-pixel budget"
            ),
        )
    }
    pub fn invalid_capture_clip(message: impl Into<String>) -> Self {
        Self::new("INVALID_CAPTURE_CLIP", message)
    }
    pub fn capture_clip_out_of_bounds(clip: &CaptureClip, width: u32, height: u32) -> Self {
        Self::new(
            "CAPTURE_CLIP_OUT_OF_BOUNDS",
            format!(
                "Clip {}x{} at ({}, {}) does not fit in the {}x{} image",
                clip.width, clip.height, clip.x, clip.y, width, height
            ),
        )
    }
    pub fn invalid_capture_image(message: impl Into<String>) -> Self {
        Self::new("INVALID_CAPTURE_IMAGE", message)
    }
    pub fn unsupported_format(format: &str) -> Self {
        Self::new(
            "UNSUPPORTED_FORMAT",
            format!("Capture format {format:?} is not supported; use png"),
        )
    }
    pub fn invalid_emulation(message: impl Into<String>) -> Self {
        Self::new("INVALID_EMULATION", message)
    }
    pub fn unsupported_emulation(field: &str) -> Self {
        Self::new(
            "UNSUPPORTED_EMULATION",
            format!("Emulation field {field:?} is not supported by this CEF build"),
        )
    }
    pub fn invalid_consent_target(message: impl Into<String>) -> Self {
        Self::new("INVALID_CONSENT_TARGET", message)
    }
    pub fn consent_target_not_found(message: impl Into<String>) -> Self {
        Self::new("CONSENT_TARGET_NOT_FOUND", message)
    }
    pub fn consent_marketing_not_confirmed() -> Self {
        Self::new(
            "CONSENT_MARKETING_NOT_CONFIRMED",
            "accept requires acceptMarketing:true; no click was sent",
        )
    }
    pub fn invalid_metric_scope(scope: &str) -> Self {
        Self::new(
            "INVALID_METRIC_SCOPE",
            format!("metrics scope must be page, resources or all; got {scope:?}"),
        )
    }
    pub fn no_dialog() -> Self {
        Self::new("NO_DIALOG", "No JavaScript dialog is pending in this space")
    }
    pub fn dialog_open(kind: &str) -> Self {
        Self::new(
            "DIALOG_OPEN",
            format!("A {kind} dialog is blocking the page; answer it with the dialog command"),
        )
    }
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
    /// B7: the space's renderer process died; probes fail fast until a new navigation.
    pub fn renderer_crashed(reason: &str) -> Self {
        Self::new(
            "RENDERER_CRASHED",
            format!(
                "The renderer process of this space terminated ({reason}); navigate or reload to recover"
            ),
        )
    }
    /// B1: the hit-test at the ref's click point found another element in front of it.
    pub fn target_obscured(reference: &str, target: &Value, hit: &Value) -> Self {
        let by = hit
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("no element");
        let obscured_by = if hit.is_object() {
            serde_json::json!({
                "ref": hit.get("ref"),
                "tag": hit.get("tag"),
                "role": hit.get("role"),
                "name": hit.get("name"),
                "path": hit.get("path"),
            })
        } else {
            Value::Null
        };
        Self::new(
            "TARGET_OBSCURED",
            format!("ref {reference} is covered at its click point by {by}; no input was sent"),
        )
        .with_details(serde_json::json!({"target": target, "obscuredBy": obscured_by}))
    }
    /// B3: mark an error raised after the action was already sent to the page.
    pub fn with_action_applied(mut self) -> Self {
        let mut details = self
            .details
            .take()
            .and_then(|details| details.as_object().cloned())
            .unwrap_or_default();
        details.insert("actionApplied".into(), Value::Bool(true));
        details.insert("effectsMayHaveApplied".into(), Value::Bool(true));
        self.details = Some(Value::Object(details));
        self
    }
}
impl From<String> for CommandError {
    fn from(message: String) -> Self {
        Self::new("COMMAND_ERROR", message)
    }
}
impl From<&str> for CommandError {
    fn from(message: &str) -> Self {
        Self::new("COMMAND_ERROR", message)
    }
}
impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for CommandError {}
