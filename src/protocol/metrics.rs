use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MetricScope {
    Page,
    Resources,
    #[default]
    All,
}
impl MetricScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Resources => "resources",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Metric {
    pub name: String,
    pub value: Option<Value>,
    pub unit: String,
    pub source: String,
    pub window: String,
    pub available: bool,
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl Metric {
    pub fn number(name: &str, value: Option<f64>, unit: &str, source: &str, window: &str) -> Self {
        let available = value.is_some();
        let valid = value.is_some_and(|value| value.is_finite() && value >= 0.0);
        let reason = if valid {
            None
        } else if value.is_none() {
            Some("not reported".into())
        } else {
            Some("negative or non-finite value".into())
        };
        Self {
            name: name.into(),
            value: value.filter(|_| available).map(|value| json!(value)),
            unit: unit.into(),
            source: source.into(),
            window: window.into(),
            available,
            valid,
            reason,
        }
    }
    pub fn string(name: &str, value: Option<&str>, unit: &str, source: &str, window: &str) -> Self {
        let available = value.is_some();
        let valid = value.is_some_and(|value| !value.is_empty());
        Self {
            name: name.into(),
            value: value.map(|value| json!(value)),
            unit: unit.into(),
            source: source.into(),
            window: window.into(),
            available,
            valid,
            reason: (!valid).then(|| "not reported".into()),
        }
    }
    pub fn unavailable(name: &str, unit: &str, source: &str, window: &str, reason: &str) -> Self {
        Self {
            name: name.into(),
            value: None,
            unit: unit.into(),
            source: source.into(),
            window: window.into(),
            available: false,
            valid: false,
            reason: Some(reason.into()),
        }
    }
}

pub fn unavailable_inp() -> Metric {
    Metric::unavailable("inp", "ms", "event-timing", "page", "no interaction")
}

pub fn validate_metric_scope(scope: &str) -> Result<MetricScope, CommandError> {
    match scope.to_ascii_lowercase().as_str() {
        "page" => Ok(MetricScope::Page),
        "resources" => Ok(MetricScope::Resources),
        "all" => Ok(MetricScope::All),
        _ => Err(CommandError::invalid_metric_scope(scope)),
    }
}

pub fn bound_resource_entries(entries: Vec<Value>, limit: u32) -> (Vec<Value>, usize, bool) {
    let total = entries.len();
    let limit = limit.max(1) as usize;
    let truncated = total > limit;
    (entries.into_iter().take(limit).collect(), total, truncated)
}
