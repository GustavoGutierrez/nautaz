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
    /// B05: no request started, answered or finished for `idleMs`, with at most
    /// `maxInflight` requests still waiting for response headers.
    NetworkQuiet {
        #[serde(default, rename = "idleMs", skip_serializing_if = "Option::is_none")]
        idle_ms: Option<u64>,
        #[serde(
            default,
            rename = "maxInflight",
            skip_serializing_if = "Option::is_none"
        )]
        max_inflight: Option<u32>,
    },
    /// Spec 053 (H04): the space's handoff ended (answered by the host, never combined).
    Handoff,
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
            Self::Handoff => "handoff",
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
                    if matches!(condition, Self::Handoff) {
                        return Err(CommandError::invalid_argument(
                            "a handoff wait cannot be combined with other conditions",
                        ));
                    }
                    condition.validate_at(depth + 1)?;
                }
                Ok(())
            }
            Self::Response { .. } => Err(CommandError::unsupported_condition(
                "response conditions require F26/F28 network instrumentation",
            )),
            Self::NetworkQuiet {
                idle_ms,
                max_inflight,
            } => {
                if let Some(idle) = idle_ms
                    && !(MIN_NETWORK_IDLE_MS..=MAX_NETWORK_IDLE_MS).contains(idle)
                {
                    return Err(CommandError::invalid_argument(format!(
                        "networkQuiet idleMs must be {MIN_NETWORK_IDLE_MS}..={MAX_NETWORK_IDLE_MS}"
                    )));
                }
                if max_inflight.is_some_and(|max| max > MAX_NETWORK_QUIET_INFLIGHT) {
                    return Err(CommandError::invalid_argument(format!(
                        "networkQuiet maxInflight must be 0..={MAX_NETWORK_QUIET_INFLIGHT}"
                    )));
                }
                Ok(())
            }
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
    /// `(idleMs, maxInflight)` with defaults applied, for `networkQuiet` only.
    pub fn network_quiet_params(&self) -> Option<(u64, usize)> {
        match self {
            Self::NetworkQuiet {
                idle_ms,
                max_inflight,
            } => Some((
                idle_ms.unwrap_or(DEFAULT_NETWORK_IDLE_MS),
                max_inflight.unwrap_or(0) as usize,
            )),
            _ => None,
        }
    }
    pub fn url_matches(&self, current: &str) -> bool {
        match self {
            Self::Url { url, mode } => mode.matches(current, url),
            _ => false,
        }
    }
}
