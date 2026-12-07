use super::*;

use crate::command::validate_pointer_target;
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
        /// Spec 041 R3: target by the shared locator instead of `ref`/`x`,`y`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locator: Option<Locator>,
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
                locator,
            } => validate_pointer_target(*x, *y, reference, *revision, locator.as_ref()),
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
    /// Spec 041 R3: the endpoint as a shared locator (drag only; touch swipes reject it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<Box<Locator>>,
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

/// Ref input after scroll-into-view: the browser routes input with its last composited
/// frame (with out-of-process iframes, viz hit-testing picks the frame that was at the point
/// before the scroll), so input waits for frames painted after the scroll. Two fresh frames
/// with the target in place settle it.
pub const SCROLL_SETTLE_FRAMES: u64 = 2;
/// One fresh frame settles it once no newer frame followed for this long: a static page
/// paints once after a scroll, and a frame composited before the scroll is always followed
/// by the post-scroll one within a frame interval (15 fps windowless rate = 67 ms).
pub const SCROLL_SETTLE_QUIET_MS: u64 = 100;
/// Ref input after scroll-into-view: upper bound of the wait; the latest point is used then.
pub const SCROLL_SETTLE_MAX_MS: u64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollSettled {
    /// Input point (top-level CSS px) from the latest probe.
    pub point: (i32, i32),
    /// `false` when accepted at [`SCROLL_SETTLE_MAX_MS`] (no fresh frame, or the target
    /// kept moving).
    pub stable: bool,
    /// Probe runs, counting the one that scrolled.
    pub probes: u32,
}

/// Settle of a ref target after scroll-into-view. The probe that scrolled gives the first
/// point at frame generation `baseline`; each frame painted after it is probed (once) and
/// the target is settled when the point holds on [`SCROLL_SETTLE_FRAMES`] fresh frames, or
/// on one fresh frame followed by [`SCROLL_SETTLE_QUIET_MS`] without another.
#[derive(Debug, Clone)]
pub struct ScrollSettle {
    baseline: u64,
    started_ms: u64,
    point: (i32, i32),
    probed_at: u64,
    probed_ms: u64,
    held: bool,
    probes: u32,
}
impl ScrollSettle {
    pub fn new(baseline: u64, point: (i32, i32), now_ms: u64) -> Self {
        Self {
            baseline,
            started_ms: now_ms,
            point,
            probed_at: baseline,
            probed_ms: now_ms,
            held: false,
            probes: 1,
        }
    }
    /// Whether a frame painted after the scroll has not been probed yet.
    pub fn wants_probe(&self, generation: u64) -> bool {
        generation > self.probed_at
    }
    /// A probe at `generation` found the target at `point`.
    pub fn probed(
        &mut self,
        point: (i32, i32),
        generation: u64,
        now_ms: u64,
    ) -> Option<ScrollSettled> {
        self.probes += 1;
        self.held = point == self.point && generation > self.baseline;
        self.point = point;
        self.probed_at = self.probed_at.max(generation);
        self.probed_ms = now_ms;
        if self.held && generation >= self.baseline.saturating_add(SCROLL_SETTLE_FRAMES) {
            return Some(self.outcome(true));
        }
        self.waiting(generation, now_ms)
    }
    /// No probe this turn (no new frame): settled after the quiet window, else only at the
    /// bound.
    pub fn waiting(&self, generation: u64, now_ms: u64) -> Option<ScrollSettled> {
        if self.held
            && generation == self.probed_at
            && now_ms.saturating_sub(self.probed_ms) >= SCROLL_SETTLE_QUIET_MS
        {
            return Some(self.outcome(true));
        }
        (now_ms.saturating_sub(self.started_ms) >= SCROLL_SETTLE_MAX_MS)
            .then(|| self.outcome(false))
    }
    fn outcome(&self, stable: bool) -> ScrollSettled {
        ScrollSettled {
            point: self.point,
            stable,
            probes: self.probes,
        }
    }
}
