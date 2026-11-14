use super::*;

use serde_json::Value;

/// Validate the JSON object emitted by the in-page probe. The probe is page-derived data:
/// it is untrusted, but a malformed shape is a probe failure rather than silent success.
fn validate_probe_node(node: &Value) -> Result<(), CommandError> {
    if !node.is_object() {
        return Err(CommandError::probe_failed("target/focus is not an object"));
    }
    for key in ["tag", "role", "name", "ref"] {
        if !node.get(key).is_some_and(Value::is_string) {
            return Err(CommandError::probe_failed(format!(
                "target/focus missing string field {key}"
            )));
        }
    }
    let rect = node
        .get("rect")
        .ok_or_else(|| CommandError::probe_failed("target/focus missing rect"))?;
    if !rect.is_object()
        || !["x", "y", "width", "height"]
            .iter()
            .all(|key| rect.get(*key).is_some_and(Value::is_number))
    {
        return Err(CommandError::probe_failed(
            "target/focus rect must contain numeric x/y/width/height",
        ));
    }
    Ok(())
}
fn probe_error(value: &Value) -> Option<CommandError> {
    value.get("error").map(|error| {
        CommandError::probe_failed(error.as_str().unwrap_or("malformed error payload"))
    })
}
pub fn parse_focus_probe(value: &Value) -> Result<Option<Value>, CommandError> {
    if let Some(error) = probe_error(value) {
        return Err(error);
    }
    let focus = value
        .get("focus")
        .ok_or_else(|| CommandError::probe_failed("missing focus field"))?;
    if focus.is_null() {
        return Ok(None);
    }
    validate_probe_node(focus)?;
    Ok(Some(focus.clone()))
}
pub fn parse_click_probe(value: &Value) -> Result<(Option<Value>, Option<Value>), CommandError> {
    if let Some(error) = probe_error(value) {
        return Err(error);
    }
    let target = value
        .get("target")
        .ok_or_else(|| CommandError::probe_failed("missing target field"))?;
    let focus = value
        .get("focus")
        .ok_or_else(|| CommandError::probe_failed("missing focus field"))?;
    let target = if target.is_null() {
        None
    } else {
        validate_probe_node(target)?;
        Some(target.clone())
    };
    let focus = if focus.is_null() {
        None
    } else {
        validate_probe_node(focus)?;
        Some(focus.clone())
    };
    Ok((target, focus))
}

/// B1: decide from the ref probe's hit-test whether input may be sent. `hitOk:false` means
/// `elementFromPoint` at the click point is neither the target nor inside it (composed
/// tree); the click fails with `TARGET_OBSCURED` and no input is sent. Probes without the
/// field (older frames) are accepted.
pub fn check_ref_hit(reference: &str, value: &Value) -> Result<(), CommandError> {
    if value.get("hitOk").and_then(Value::as_bool) != Some(false) {
        return Ok(());
    }
    let target = value.get("target").cloned().unwrap_or(Value::Null);
    let hit = value.get("hit").cloned().unwrap_or(Value::Null);
    Err(CommandError::target_obscured(reference, &target, &hit))
}
