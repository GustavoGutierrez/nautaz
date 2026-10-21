use super::*;

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConsentEvent {
    pub timestamp_ms: u64,
    pub action: String,
    pub target: String,
    pub target_ref: Option<String>,
    pub target_selector: Option<String>,
    pub target_text: Option<String>,
    pub url: String,
    pub navigation_id: u64,
    pub result: String,
}

#[derive(Debug, Clone, Default)]
pub struct ConsentTimeline {
    events: Vec<ConsentEvent>,
    dropped: u64,
}
impl ConsentTimeline {
    pub fn events(&self) -> &[ConsentEvent] {
        &self.events
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn push(&mut self, event: ConsentEvent) {
        if self.events.len() >= MAX_CONSENT_EVENTS {
            self.events.remove(0);
            self.dropped += 1;
        }
        self.events.push(event);
    }
}

pub fn validate_consent(
    action: &str,
    reference: Option<&str>,
    selector: Option<&str>,
    text: Option<&str>,
    accept_marketing: bool,
) -> Result<(), CommandError> {
    let action = action.to_ascii_lowercase();
    if action == "accept" && !accept_marketing {
        return Err(CommandError::consent_marketing_not_confirmed());
    }
    if action != "reject" && action != "accept" {
        return Err(CommandError::invalid_consent_target(
            "action must be reject or accept",
        ));
    }
    let targets = [reference.is_some(), selector.is_some(), text.is_some()]
        .into_iter()
        .filter(|present| *present)
        .count();
    if targets != 1 {
        return Err(CommandError::invalid_consent_target(
            "consent requires exactly one of ref, selector or text",
        ));
    }
    if let Some(reference) = reference
        && validate_reference(reference).is_err()
    {
        return Err(CommandError::invalid_consent_target(format!(
            "invalid consent ref {reference:?}; expected r<number>"
        )));
    }
    if let Some(selector) = selector
        && selector.trim().is_empty()
    {
        return Err(CommandError::invalid_consent_target(
            "consent selector cannot be empty",
        ));
    }
    if let Some(text) = text
        && text.trim().is_empty()
    {
        return Err(CommandError::invalid_consent_target(
            "consent text cannot be empty",
        ));
    }
    Ok(())
}
