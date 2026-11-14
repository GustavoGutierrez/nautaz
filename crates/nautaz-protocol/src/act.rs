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
    /// F23 touch gesture (tap/longPress/swipe/pinch), same contract as the `touch` command.
    Touch {
        gesture: TouchGesture,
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
            Self::Touch { .. } => "touch",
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
            Self::Touch { gesture } => gesture.validate(),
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

/// Refs are page-issued identifiers like `r12` (top-level document) or `f3:r12` (F24
/// cross-origin frame `f3`); the host rejects malformed refs before touching the page.
/// Refs are page-derived and never authorization.
pub fn validate_reference(reference: &str) -> Result<(), CommandError> {
    parse_reference(reference).map(|_| ())
}

/// B3: a fresh frame counts as settled after this long without a newer one.
pub const FRAME_STABLE_MS: u64 = 200;
/// B3: on pages that repaint continuously the first fresh frame is accepted after this
/// long, even if it never became stable.
pub const FRAME_MAX_SETTLE_MS: u64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSettled {
    pub generation: u64,
    /// `false` when accepted at the max-settle bound while still repainting.
    pub stable: bool,
}

/// B3: bounded frame settle for `act` without `wait`. Feed it the current frame generation
/// and a monotonic time in ms; it answers once a frame newer than the baseline is stable
/// for `FRAME_STABLE_MS`, or `FRAME_MAX_SETTLE_MS` after the first fresh frame.
#[derive(Debug, Clone)]
pub struct FrameSettle {
    baseline: u64,
    first_fresh_ms: Option<u64>,
    last: Option<(u64, u64)>,
}
impl FrameSettle {
    pub fn new(baseline: u64) -> Self {
        Self {
            baseline,
            first_fresh_ms: None,
            last: None,
        }
    }
    pub fn observe(&mut self, generation: u64, now_ms: u64) -> Option<FrameSettled> {
        if generation <= self.baseline {
            return None;
        }
        let first = *self.first_fresh_ms.get_or_insert(now_ms);
        match self.last {
            Some((last, since)) if last == generation => {
                if now_ms.saturating_sub(since) >= FRAME_STABLE_MS {
                    return Some(FrameSettled {
                        generation,
                        stable: true,
                    });
                }
            }
            _ => self.last = Some((generation, now_ms)),
        }
        (now_ms.saturating_sub(first) >= FRAME_MAX_SETTLE_MS).then_some(FrameSettled {
            generation,
            stable: false,
        })
    }
}
