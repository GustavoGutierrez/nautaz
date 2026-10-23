use super::*;

use crate::command::validate_point_or_ref;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ActAction {
    Click {
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
    },
    Type {
        text: String,
    },
    Fill {
        text: String,
    },
    Press {
        key: String,
    },
    Clear,
    Navigate {
        url: String,
    },
}
impl ActAction {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::Type { .. } => "type",
            Self::Fill { .. } => "fill",
            Self::Press { .. } => "press",
            Self::Clear => "clear",
            Self::Navigate { .. } => "navigate",
        }
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        match self {
            Self::Type { text } | Self::Fill { text } => validate_text(text),
            Self::Press { key } => {
                KeyChord::parse(key)?;
                Ok(())
            }
            Self::Navigate { url } => validate_navigation_url(url),
            Self::Click {
                x,
                y,
                reference,
                revision,
            } => validate_point_or_ref(*x, *y, reference, *revision),
            Self::Clear => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActInclude {
    #[serde(default)]
    pub snapshot: bool,
    #[serde(default)]
    pub screenshot: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScrollEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DragPoint {
    #[serde(default)]
    pub x: Option<i32>,
    #[serde(default)]
    pub y: Option<i32>,
    #[serde(rename = "ref", default)]
    pub reference: Option<String>,
}

pub(crate) fn default_click_count() -> u32 {
    1
}
pub(crate) fn default_drag_steps() -> u32 {
    8
}

/// Refs are page-issued identifiers like `r12`; the host rejects malformed refs before
/// touching the page. Refs are page-derived and never authorization.
pub fn validate_reference(reference: &str) -> Result<(), CommandError> {
    let Some(number) = reference.strip_prefix('r') else {
        return Err(CommandError::invalid_argument(format!(
            "invalid ref {reference:?}; expected r<number>"
        )));
    };
    if number.is_empty()
        || number.len() > 12
        || number.starts_with('0')
        || !number.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(CommandError::invalid_argument(format!(
            "invalid ref {reference:?}; expected r<number>"
        )));
    }
    Ok(())
}
