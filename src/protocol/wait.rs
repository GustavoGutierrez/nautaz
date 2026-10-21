use super::*;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UrlMatchMode {
    #[default]
    Contains,
    Equals,
}
impl UrlMatchMode {
    pub fn matches(self, current: &str, expected: &str) -> bool {
        match self {
            Self::Contains => current.contains(expected),
            Self::Equals => current == expected,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum WaitCondition {
    Load,
    DomReady,
    Selector {
        selector: String,
    },
    Text {
        text: String,
    },
    Role {
        role: String,
        #[serde(default)]
        name: Option<String>,
    },
    Url {
        url: String,
        #[serde(default)]
        mode: UrlMatchMode,
    },
    All {
        conditions: Vec<WaitCondition>,
    },
    /// Parsed so the CLI can return a typed error instead of a generic serde failure.
    Response {
        #[serde(default)]
        url: Option<String>,
    },
    /// Parsed so the CLI can return a typed error instead of a generic serde failure.
    NetworkQuiet {
        #[serde(default)]
        idle_ms: Option<u64>,
    },
}
impl WaitCondition {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::DomReady => "domReady",
            Self::Selector { .. } => "selector",
            Self::Text { .. } => "text",
            Self::Role { .. } => "role",
            Self::Url { .. } => "url",
            Self::All { .. } => "all",
            Self::Response { .. } => "response",
            Self::NetworkQuiet { .. } => "networkQuiet",
        }
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        self.validate_at(0)
    }
    fn validate_at(&self, depth: usize) -> Result<(), CommandError> {
        if depth > 3 {
            return Err(CommandError::invalid_argument(
                "wait condition nesting exceeds 3",
            ));
        }
        match self {
            Self::Load | Self::DomReady => Ok(()),
            Self::Selector { selector } if selector.trim().is_empty() => Err(
                CommandError::invalid_argument("selector condition requires a selector"),
            ),
            Self::Text { text } if text.trim().is_empty() => Err(CommandError::invalid_argument(
                "text condition requires text",
            )),
            Self::Role { role, .. } if role.trim().is_empty() => Err(
                CommandError::invalid_argument("role condition requires a role"),
            ),
            Self::Url { url, .. } if url.trim().is_empty() => Err(CommandError::invalid_argument(
                "url condition requires a URL fragment",
            )),
            Self::All { conditions } => {
                if conditions.is_empty() || conditions.len() > MAX_WAIT_CONDITIONS {
                    return Err(CommandError::invalid_argument(format!(
                        "all condition requires 1..={MAX_WAIT_CONDITIONS} conditions"
                    )));
                }
                for condition in conditions {
                    condition.validate_at(depth + 1)?;
                }
                Ok(())
            }
            Self::Response { .. } => Err(CommandError::unsupported_condition(
                "response conditions require F26/F28 network instrumentation",
            )),
            Self::NetworkQuiet { .. } => Err(CommandError::unsupported_condition(
                "networkQuiet requires F26/F28 network instrumentation",
            )),
            _ => Ok(()),
        }
    }
    pub fn needs_dom(&self) -> bool {
        match self {
            Self::DomReady | Self::Selector { .. } | Self::Text { .. } | Self::Role { .. } => true,
            Self::All { conditions } => conditions.iter().any(Self::needs_dom),
            _ => false,
        }
    }
    pub fn url_matches(&self, current: &str) -> bool {
        match self {
            Self::Url { url, mode } => mode.matches(current, url),
            _ => false,
        }
    }
}
