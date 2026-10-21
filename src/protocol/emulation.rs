use super::*;

use serde::{Deserialize, Serialize};

pub const EMULATION_FIELDS: [&str; 7] = [
    "dpr",
    "userAgent",
    "acceptLanguage",
    "timezone",
    "colorScheme",
    "reducedMotion",
    "touch",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmulationState {
    #[serde(default)]
    pub dpr: Option<f64>,
    #[serde(rename = "userAgent", default)]
    pub user_agent: Option<String>,
    #[serde(rename = "acceptLanguage", default)]
    pub accept_language: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(rename = "colorScheme", default)]
    pub color_scheme: Option<String>,
    #[serde(rename = "reducedMotion", default)]
    pub reduced_motion: Option<String>,
    #[serde(default)]
    pub touch: Option<bool>,
}
impl EmulationState {
    pub fn is_empty(&self) -> bool {
        self.present_fields().is_empty()
    }
    pub fn present_fields(&self) -> Vec<&'static str> {
        let mut fields = Vec::new();
        if self.dpr.is_some() {
            fields.push("dpr");
        }
        if self.user_agent.is_some() {
            fields.push("userAgent");
        }
        if self.accept_language.is_some() {
            fields.push("acceptLanguage");
        }
        if self.timezone.is_some() {
            fields.push("timezone");
        }
        if self.color_scheme.is_some() {
            fields.push("colorScheme");
        }
        if self.reduced_motion.is_some() {
            fields.push("reducedMotion");
        }
        if self.touch.is_some() {
            fields.push("touch");
        }
        fields
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

pub fn validate_emulation_patch(patch: &EmulationState, reset: bool) -> Result<(), CommandError> {
    let fields = patch.present_fields();
    if reset && !fields.is_empty() {
        return Err(CommandError::invalid_emulation(
            "reset cannot be combined with emulation fields",
        ));
    }
    if !reset && fields.is_empty() {
        return Err(CommandError::invalid_emulation(
            "emulation requires at least one field or reset:true",
        ));
    }
    if let Some(dpr) = patch.dpr
        && (!dpr.is_finite() || !(0.5..=4.0).contains(&dpr))
    {
        return Err(CommandError::invalid_emulation(
            "dpr must be finite and in 0.5..=4.0",
        ));
    }
    if let Some(user_agent) = patch.user_agent.as_deref()
        && (user_agent.is_empty()
            || user_agent.len() > 1024
            || user_agent.chars().any(char::is_control))
    {
        return Err(CommandError::invalid_emulation(
            "userAgent must be 1..=1024 bytes without control characters",
        ));
    }
    if let Some(language) = patch.accept_language.as_deref()
        && (language.trim().is_empty() || language.len() > 200)
    {
        return Err(CommandError::invalid_emulation(
            "acceptLanguage must be 1..=200 bytes",
        ));
    }
    if let Some(timezone) = patch.timezone.as_deref()
        && (timezone.trim().is_empty() || timezone.len() > 100)
    {
        return Err(CommandError::invalid_emulation(
            "timezone must be 1..=100 bytes",
        ));
    }
    if let Some(scheme) = patch.color_scheme.as_deref()
        && scheme != "light"
        && scheme != "dark"
    {
        return Err(CommandError::invalid_emulation(
            "colorScheme must be light or dark",
        ));
    }
    if let Some(motion) = patch.reduced_motion.as_deref()
        && motion != "reduce"
        && motion != "no-preference"
    {
        return Err(CommandError::invalid_emulation(
            "reducedMotion must be reduce or no-preference",
        ));
    }
    Ok(())
}

pub fn merge_emulation(state: &mut EmulationState, patch: &EmulationState) {
    if patch.dpr.is_some() {
        state.dpr = patch.dpr;
    }
    if patch.user_agent.is_some() {
        state.user_agent = patch.user_agent.clone();
    }
    if patch.accept_language.is_some() {
        state.accept_language = patch.accept_language.clone();
    }
    if patch.timezone.is_some() {
        state.timezone = patch.timezone.clone();
    }
    if patch.color_scheme.is_some() {
        state.color_scheme = patch.color_scheme.clone();
    }
    if patch.reduced_motion.is_some() {
        state.reduced_motion = patch.reduced_motion.clone();
    }
    if patch.touch.is_some() {
        state.touch = patch.touch;
    }
}
