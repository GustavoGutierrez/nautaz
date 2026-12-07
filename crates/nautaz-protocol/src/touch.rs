//! F23 touch OSR: gesture contract, limits and the pure touch-event plan the CEF engine
//! replays through `BrowserHost::send_touch_event`. No CEF types here.

use super::*;

use crate::command::validate_point_or_ref;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_TOUCH_STEPS: u32 = 100;
pub const DEFAULT_TOUCH_STEPS: u32 = 10;
pub const DEFAULT_TOUCH_DURATION_MS: u64 = 300;
pub const DEFAULT_LONG_PRESS_MS: u64 = 800;
pub const MAX_TOUCH_DURATION_MS: u64 = 10_000;
/// Press-to-release time of a tap: well under Chromium's long-press threshold.
pub const TAP_HOLD_MS: u64 = 50;
/// Simultaneous touch points a gesture may use (ids `0..MAX_TOUCH_POINTS`).
pub const MAX_TOUCH_POINTS: i32 = 2;
pub const MIN_PINCH_DISTANCE: u32 = 2;
pub const MAX_PINCH_DISTANCE: u32 = 4_000;

fn default_long_press_ms() -> u64 {
    DEFAULT_LONG_PRESS_MS
}
fn default_touch_duration_ms() -> u64 {
    DEFAULT_TOUCH_DURATION_MS
}
fn default_touch_steps() -> u32 {
    DEFAULT_TOUCH_STEPS
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum TouchGesture {
    Tap {
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
    },
    LongPress {
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default = "default_long_press_ms")]
        ms: u64,
    },
    Swipe {
        from: DragPoint,
        to: DragPoint,
        #[serde(rename = "durationMs", default = "default_touch_duration_ms")]
        duration_ms: u64,
        #[serde(default = "default_touch_steps")]
        steps: u32,
        #[serde(default)]
        revision: Option<u64>,
    },
    /// Two-finger horizontal pinch centred on `x`,`y` (ids 0 and 1).
    Pinch {
        x: i32,
        y: i32,
        #[serde(rename = "startDistance")]
        start_distance: u32,
        #[serde(rename = "endDistance")]
        end_distance: u32,
        #[serde(rename = "durationMs", default = "default_touch_duration_ms")]
        duration_ms: u64,
        #[serde(default = "default_touch_steps")]
        steps: u32,
    },
}

fn validate_duration(name: &str, value: u64) -> Result<(), CommandError> {
    if !(1..=MAX_TOUCH_DURATION_MS).contains(&value) {
        return Err(CommandError::invalid_argument(format!(
            "touch {name} must be 1..={MAX_TOUCH_DURATION_MS}"
        )));
    }
    Ok(())
}
fn validate_steps(steps: u32) -> Result<(), CommandError> {
    if !(1..=MAX_TOUCH_STEPS).contains(&steps) {
        return Err(CommandError::invalid_argument(format!(
            "touch steps must be 1..={MAX_TOUCH_STEPS}"
        )));
    }
    Ok(())
}

impl TouchGesture {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Tap { .. } => "tap",
            Self::LongPress { .. } => "longPress",
            Self::Swipe { .. } => "swipe",
            Self::Pinch { .. } => "pinch",
        }
    }
    /// Static validation (shape, ranges). Viewport bounds are checked by `touch_frames`
    /// once refs are resolved to points.
    pub fn validate(&self) -> Result<(), CommandError> {
        match self {
            Self::Tap {
                x,
                y,
                reference,
                revision,
            } => validate_point_or_ref(*x, *y, reference, *revision),
            Self::LongPress {
                x,
                y,
                reference,
                revision,
                ms,
            } => {
                validate_point_or_ref(*x, *y, reference, *revision)?;
                validate_duration("ms", *ms)
            }
            Self::Swipe {
                from,
                to,
                duration_ms,
                steps,
                revision,
            } => {
                if from.locator.is_some() || to.locator.is_some() {
                    return Err(CommandError::invalid_argument(
                        "swipe points take ref or x/y, not locator (find the ref first)",
                    ));
                }
                validate_point_or_ref(from.x, from.y, &from.reference, None)?;
                validate_point_or_ref(to.x, to.y, &to.reference, None)?;
                if revision.is_some() && from.reference.is_none() && to.reference.is_none() {
                    return Err(CommandError::invalid_argument(
                        "revision requires at least one ref in swipe",
                    ));
                }
                validate_duration("durationMs", *duration_ms)?;
                validate_steps(*steps)
            }
            Self::Pinch {
                x,
                y,
                start_distance,
                end_distance,
                duration_ms,
                steps,
            } => {
                validate_point_or_ref(Some(*x), Some(*y), &None, None)?;
                for distance in [start_distance, end_distance] {
                    if !(MIN_PINCH_DISTANCE..=MAX_PINCH_DISTANCE).contains(distance) {
                        return Err(CommandError::invalid_argument(format!(
                            "pinch distances must be {MIN_PINCH_DISTANCE}..={MAX_PINCH_DISTANCE}"
                        )));
                    }
                }
                if start_distance == end_distance {
                    return Err(CommandError::invalid_argument(
                        "pinch startDistance and endDistance must differ",
                    ));
                }
                validate_duration("durationMs", *duration_ms)?;
                validate_steps(*steps)
            }
        }
    }
    /// Rewrite every ref (plan placeholders / interpolation); points and limits are kept.
    pub fn map_refs(
        &self,
        mut map: impl FnMut(&str) -> Result<String, CommandError>,
    ) -> Result<Self, CommandError> {
        let mut one = |value: &Option<String>| -> Result<Option<String>, CommandError> {
            value.as_deref().map(&mut map).transpose()
        };
        Ok(match self {
            Self::Tap {
                x,
                y,
                reference,
                revision,
            } => Self::Tap {
                x: *x,
                y: *y,
                reference: one(reference)?,
                revision: *revision,
            },
            Self::LongPress {
                x,
                y,
                reference,
                revision,
                ms,
            } => Self::LongPress {
                x: *x,
                y: *y,
                reference: one(reference)?,
                revision: *revision,
                ms: *ms,
            },
            Self::Swipe {
                from,
                to,
                duration_ms,
                steps,
                revision,
            } => Self::Swipe {
                from: DragPoint {
                    reference: one(&from.reference)?,
                    ..from.clone()
                },
                to: DragPoint {
                    reference: one(&to.reference)?,
                    ..to.clone()
                },
                duration_ms: *duration_ms,
                steps: *steps,
                revision: *revision,
            },
            Self::Pinch { .. } => self.clone(),
        })
    }
}

/// A gesture whose refs are already resolved to viewport points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedTouch {
    Tap {
        at: (i32, i32),
    },
    LongPress {
        at: (i32, i32),
        ms: u64,
    },
    Swipe {
        from: (i32, i32),
        to: (i32, i32),
        duration_ms: u64,
        steps: u32,
    },
    Pinch {
        center: (i32, i32),
        start_distance: u32,
        end_distance: u32,
        duration_ms: u64,
        steps: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TouchPhase {
    Pressed,
    Moved,
    Released,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TouchSignal {
    pub id: i32,
    pub x: f32,
    pub y: f32,
    pub phase: TouchPhase,
}

/// Signals sent together after waiting `wait_ms` (pumping the CEF loop meanwhile).
#[derive(Debug, Clone, PartialEq)]
pub struct TouchFrame {
    pub wait_ms: u64,
    pub signals: Vec<TouchSignal>,
}

/// Active touch points by id. Enforces CEF's order (one press, moves, one release or
/// cancel per id) so a malformed sequence is rejected before reaching the renderer, and
/// lists what must be cancelled if a gesture is interrupted.
#[derive(Debug, Clone, Default)]
pub struct TouchTracker {
    active: BTreeMap<i32, (f32, f32)>,
}
impl TouchTracker {
    pub fn apply(&mut self, signal: &TouchSignal) -> Result<(), CommandError> {
        if !(0..MAX_TOUCH_POINTS).contains(&signal.id) {
            return Err(CommandError::invalid_argument(format!(
                "touch id {} outside 0..{MAX_TOUCH_POINTS}",
                signal.id
            )));
        }
        let active = self.active.contains_key(&signal.id);
        match (signal.phase, active) {
            (TouchPhase::Pressed, false) | (TouchPhase::Moved, true) => {
                self.active.insert(signal.id, (signal.x, signal.y));
                Ok(())
            }
            (TouchPhase::Released | TouchPhase::Cancelled, true) => {
                self.active.remove(&signal.id);
                Ok(())
            }
            (TouchPhase::Pressed, true) => Err(CommandError::invalid_argument(format!(
                "touch id {} is already pressed",
                signal.id
            ))),
            _ => Err(CommandError::invalid_argument(format!(
                "touch id {} is not pressed",
                signal.id
            ))),
        }
    }
    pub fn active_ids(&self) -> Vec<i32> {
        self.active.keys().copied().collect()
    }
    /// `cancelled` signals for every active point, at its last position; clears the tracker.
    pub fn cancel_all(&mut self) -> Vec<TouchSignal> {
        std::mem::take(&mut self.active)
            .into_iter()
            .map(|(id, (x, y))| TouchSignal {
                id,
                x,
                y,
                phase: TouchPhase::Cancelled,
            })
            .collect()
    }
}

/// `steps` points from `from` (exclusive) to `to` (inclusive, exact), evenly spaced.
pub fn interpolate_touch_path(from: (f32, f32), to: (f32, f32), steps: u32) -> Vec<(f32, f32)> {
    let steps = steps.max(1);
    (1..=steps)
        .map(|index| {
            if index == steps {
                return to;
            }
            let t = index as f32 / steps as f32;
            (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
        })
        .collect()
}

/// Split `duration_ms` across `steps` waits whose sum is exactly `duration_ms`.
pub fn step_waits(duration_ms: u64, steps: u32) -> Vec<u64> {
    let steps = u64::from(steps.max(1));
    let base = duration_ms / steps;
    let extra = duration_ms % steps;
    (0..steps)
        .map(|index| base + u64::from(index < extra))
        .collect()
}

fn in_viewport(point: (f32, f32), viewport: &Viewport) -> bool {
    point.0 >= 0.0
        && point.1 >= 0.0
        && point.0 < viewport.width as f32
        && point.1 < viewport.height as f32
}

fn signal(id: i32, point: (f32, f32), phase: TouchPhase) -> TouchSignal {
    TouchSignal {
        id,
        x: point.0,
        y: point.1,
        phase,
    }
}

fn pinch_fingers(center: (i32, i32), distance: u32) -> [(f32, f32); 2] {
    let half = distance as f32 / 2.0;
    let (x, y) = (center.0 as f32, center.1 as f32);
    [(x - half, y), (x + half, y)]
}

fn float(point: (i32, i32)) -> (f32, f32) {
    (point.0 as f32, point.1 as f32)
}

/// The full touch-event plan of a resolved gesture: every point inside the viewport and
/// every id pressed, moved and released in order (checked with `TouchTracker`).
pub fn touch_frames(
    gesture: &ResolvedTouch,
    viewport: &Viewport,
) -> Result<Vec<TouchFrame>, CommandError> {
    let mut frames = Vec::new();
    match *gesture {
        ResolvedTouch::Tap { at } | ResolvedTouch::LongPress { at, .. } => {
            let hold = match *gesture {
                ResolvedTouch::LongPress { ms, .. } => ms,
                _ => TAP_HOLD_MS,
            };
            let at = float(at);
            frames.push(TouchFrame {
                wait_ms: 0,
                signals: vec![signal(0, at, TouchPhase::Pressed)],
            });
            frames.push(TouchFrame {
                wait_ms: hold,
                signals: vec![signal(0, at, TouchPhase::Released)],
            });
        }
        ResolvedTouch::Swipe {
            from,
            to,
            duration_ms,
            steps,
        } => {
            let (from, to) = (float(from), float(to));
            frames.push(TouchFrame {
                wait_ms: 0,
                signals: vec![signal(0, from, TouchPhase::Pressed)],
            });
            let path = interpolate_touch_path(from, to, steps);
            for (point, wait_ms) in path.iter().zip(step_waits(duration_ms, steps)) {
                frames.push(TouchFrame {
                    wait_ms,
                    signals: vec![signal(0, *point, TouchPhase::Moved)],
                });
            }
            frames.push(TouchFrame {
                wait_ms: 0,
                signals: vec![signal(0, to, TouchPhase::Released)],
            });
        }
        ResolvedTouch::Pinch {
            center,
            start_distance,
            end_distance,
            duration_ms,
            steps,
        } => {
            let start = pinch_fingers(center, start_distance);
            let end = pinch_fingers(center, end_distance);
            frames.push(TouchFrame {
                wait_ms: 0,
                signals: vec![
                    signal(0, start[0], TouchPhase::Pressed),
                    signal(1, start[1], TouchPhase::Pressed),
                ],
            });
            let left = interpolate_touch_path(start[0], end[0], steps);
            let right = interpolate_touch_path(start[1], end[1], steps);
            for ((l, r), wait_ms) in left.iter().zip(&right).zip(step_waits(duration_ms, steps)) {
                frames.push(TouchFrame {
                    wait_ms,
                    signals: vec![
                        signal(0, *l, TouchPhase::Moved),
                        signal(1, *r, TouchPhase::Moved),
                    ],
                });
            }
            frames.push(TouchFrame {
                wait_ms: 0,
                signals: vec![
                    signal(0, end[0], TouchPhase::Released),
                    signal(1, end[1], TouchPhase::Released),
                ],
            });
        }
    }
    let mut tracker = TouchTracker::default();
    for frame in &frames {
        for signal in &frame.signals {
            if !in_viewport((signal.x, signal.y), viewport) {
                return Err(CommandError::new(
                    "OUT_OF_VIEWPORT",
                    format!(
                        "touch point ({}, {}) is outside the {}x{} viewport",
                        signal.x, signal.y, viewport.width, viewport.height
                    ),
                )
                .with_details(serde_json::json!({
                    "x": signal.x,
                    "y": signal.y,
                    "width": viewport.width,
                    "height": viewport.height
                })));
            }
            tracker.apply(signal)?;
        }
    }
    debug_assert!(tracker.active_ids().is_empty());
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Viewport {
        Viewport {
            width: 800,
            height: 600,
        }
    }
    fn parse(json: &str) -> Result<TouchGesture, serde_json::Error> {
        serde_json::from_str(json)
    }

    #[test]
    fn gesture_validation_limits() {
        let tap = parse(r#"{"kind":"tap","x":10,"y":20}"#).unwrap();
        assert!(tap.validate().is_ok());
        assert!(
            parse(r#"{"kind":"tap","ref":"r3","revision":2}"#)
                .unwrap()
                .validate()
                .is_ok()
        );
        for bad in [
            r#"{"kind":"tap","x":10}"#,
            r#"{"kind":"tap","x":-1,"y":5}"#,
            r#"{"kind":"tap","x":1,"y":5,"ref":"r1"}"#,
            r#"{"kind":"tap","x":1,"y":5,"revision":1}"#,
            r#"{"kind":"tap","ref":"bogus"}"#,
            r#"{"kind":"longPress","x":1,"y":1,"ms":0}"#,
            r#"{"kind":"longPress","x":1,"y":1,"ms":10001}"#,
            r#"{"kind":"swipe","from":{"x":1,"y":1},"to":{"x":2,"y":2},"steps":0}"#,
            r#"{"kind":"swipe","from":{"x":1,"y":1},"to":{"x":2,"y":2},"steps":101}"#,
            r#"{"kind":"swipe","from":{"x":1,"y":1},"to":{"x":2,"y":2},"durationMs":0}"#,
            r#"{"kind":"swipe","from":{"x":1,"y":1},"to":{"x":2,"y":2},"revision":3}"#,
            r#"{"kind":"pinch","x":100,"y":100,"startDistance":50,"endDistance":50}"#,
            r#"{"kind":"pinch","x":100,"y":100,"startDistance":1,"endDistance":50}"#,
            r#"{"kind":"pinch","x":100,"y":100,"startDistance":50,"endDistance":4001}"#,
        ] {
            let gesture = parse(bad).unwrap();
            assert_eq!(
                gesture.validate().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{bad}"
            );
        }
        for edge in [
            r#"{"kind":"longPress","x":1,"y":1,"ms":10000}"#,
            r#"{"kind":"swipe","from":{"x":1,"y":1},"to":{"ref":"r2"},"steps":100,"revision":1}"#,
            r#"{"kind":"swipe","from":{"x":1,"y":1},"to":{"x":2,"y":2},"steps":1,"durationMs":1}"#,
        ] {
            assert!(parse(edge).unwrap().validate().is_ok(), "{edge}");
        }
        assert!(parse(r#"{"kind":"tap","x":1,"y":1,"extra":true}"#).is_err());
        assert!(parse(r#"{"kind":"rotate","x":1,"y":1}"#).is_err());
        let defaults =
            parse(r#"{"kind":"swipe","from":{"x":1,"y":1},"to":{"x":2,"y":2}}"#).unwrap();
        assert_eq!(
            defaults,
            TouchGesture::Swipe {
                from: DragPoint {
                    x: Some(1),
                    y: Some(1),
                    reference: None,
                    locator: None,
                },
                to: DragPoint {
                    x: Some(2),
                    y: Some(2),
                    reference: None,
                    locator: None,
                },
                duration_ms: DEFAULT_TOUCH_DURATION_MS,
                steps: DEFAULT_TOUCH_STEPS,
                revision: None,
            }
        );
        let long = parse(r#"{"kind":"longPress","x":1,"y":1}"#).unwrap();
        assert!(matches!(
            long,
            TouchGesture::LongPress {
                ms: DEFAULT_LONG_PRESS_MS,
                ..
            }
        ));
    }

    #[test]
    fn swipe_interpolation_is_even_and_exact() {
        let path = interpolate_touch_path((0.0, 100.0), (100.0, 0.0), 4);
        assert_eq!(
            path,
            vec![(25.0, 75.0), (50.0, 50.0), (75.0, 25.0), (100.0, 0.0)]
        );
        assert_eq!(
            interpolate_touch_path((3.0, 3.0), (7.0, 9.0), 1),
            vec![(7.0, 9.0)]
        );
        let long = interpolate_touch_path((0.0, 0.0), (1.0, 333.0), 100);
        assert_eq!(long.len(), 100);
        assert_eq!(*long.last().unwrap(), (1.0, 333.0));
        assert_eq!(step_waits(300, 4), vec![75, 75, 75, 75]);
        assert_eq!(step_waits(10, 3), vec![4, 3, 3]);
        assert_eq!(step_waits(1, 3).iter().sum::<u64>(), 1);
    }

    #[test]
    fn touch_frames_follow_cef_order_and_timing() {
        let tap = touch_frames(&ResolvedTouch::Tap { at: (10, 20) }, &viewport()).unwrap();
        assert_eq!(tap.len(), 2);
        assert_eq!(tap[0].signals[0].phase, TouchPhase::Pressed);
        assert_eq!(tap[1].signals[0].phase, TouchPhase::Released);
        assert_eq!(tap[1].wait_ms, TAP_HOLD_MS);

        let long = touch_frames(
            &ResolvedTouch::LongPress {
                at: (1, 1),
                ms: 900,
            },
            &viewport(),
        )
        .unwrap();
        assert_eq!(long.iter().map(|f| f.wait_ms).sum::<u64>(), 900);

        let swipe = ResolvedTouch::Swipe {
            from: (100, 500),
            to: (100, 100),
            duration_ms: 250,
            steps: 5,
        };
        let frames = touch_frames(&swipe, &viewport()).unwrap();
        let phases: Vec<TouchPhase> = frames.iter().map(|f| f.signals[0].phase).collect();
        assert_eq!(phases.first(), Some(&TouchPhase::Pressed));
        assert_eq!(
            phases.iter().filter(|p| **p == TouchPhase::Moved).count(),
            5
        );
        assert_eq!(phases.last(), Some(&TouchPhase::Released));
        assert_eq!(frames.iter().map(|f| f.wait_ms).sum::<u64>(), 250);
        let ys: Vec<f32> = frames.iter().map(|f| f.signals[0].y).collect();
        assert_eq!(ys, vec![500.0, 420.0, 340.0, 260.0, 180.0, 100.0, 100.0]);

        let pinch = ResolvedTouch::Pinch {
            center: (400, 300),
            start_distance: 100,
            end_distance: 300,
            duration_ms: 100,
            steps: 2,
        };
        let frames = touch_frames(&pinch, &viewport()).unwrap();
        assert_eq!(frames.len(), 4);
        assert!(frames.iter().all(|f| f.signals.len() == 2));
        assert_eq!(
            (frames[0].signals[0].x, frames[0].signals[1].x),
            (350.0, 450.0)
        );
        assert_eq!(
            (frames[3].signals[0].x, frames[3].signals[1].x),
            (250.0, 550.0)
        );
        assert_eq!(
            frames[0].signals.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![0, 1]
        );
    }

    #[test]
    fn touch_frames_reject_points_outside_viewport() {
        for gesture in [
            ResolvedTouch::Tap { at: (800, 10) },
            ResolvedTouch::Tap { at: (10, 600) },
            ResolvedTouch::Tap { at: (-1, 10) },
            ResolvedTouch::Swipe {
                from: (10, 10),
                to: (10, 900),
                duration_ms: 10,
                steps: 3,
            },
            // A finger of the pinch leaves the viewport even though the centre is inside.
            ResolvedTouch::Pinch {
                center: (100, 100),
                start_distance: 50,
                end_distance: 400,
                duration_ms: 10,
                steps: 2,
            },
        ] {
            let error = touch_frames(&gesture, &viewport()).unwrap_err();
            assert_eq!(error.code, "OUT_OF_VIEWPORT", "{gesture:?}");
        }
        assert!(touch_frames(&ResolvedTouch::Tap { at: (799, 599) }, &viewport()).is_ok());
    }

    #[test]
    fn tracker_enforces_touch_ids_and_cancels_active_points() {
        let mut tracker = TouchTracker::default();
        let s = |id, phase| TouchSignal {
            id,
            x: 1.0,
            y: 2.0,
            phase,
        };
        assert_eq!(
            tracker.apply(&s(0, TouchPhase::Moved)).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            tracker.apply(&s(0, TouchPhase::Released)).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert!(tracker.apply(&s(2, TouchPhase::Pressed)).is_err());
        assert!(tracker.apply(&s(-1, TouchPhase::Pressed)).is_err());
        tracker.apply(&s(0, TouchPhase::Pressed)).unwrap();
        assert!(tracker.apply(&s(0, TouchPhase::Pressed)).is_err());
        tracker.apply(&s(1, TouchPhase::Pressed)).unwrap();
        tracker
            .apply(&TouchSignal {
                id: 1,
                x: 9.0,
                y: 8.0,
                phase: TouchPhase::Moved,
            })
            .unwrap();
        tracker.apply(&s(0, TouchPhase::Released)).unwrap();
        assert_eq!(tracker.active_ids(), vec![1]);
        let cancelled = tracker.cancel_all();
        assert_eq!(
            cancelled,
            vec![TouchSignal {
                id: 1,
                x: 9.0,
                y: 8.0,
                phase: TouchPhase::Cancelled
            }]
        );
        assert!(tracker.active_ids().is_empty());
    }

    #[test]
    fn touch_is_wired_into_command_act_and_plan() {
        let command: Command = serde_json::from_str(
            r#"{"method":"touch","params":{"space":"s","gesture":{"kind":"tap","ref":"r2","revision":1},"lease":"t"}}"#,
        )
        .unwrap();
        command.validate().unwrap();
        assert!(command.requires_lease());
        assert_eq!(command.lease_token(), Some("t"));
        let invalid: Command = serde_json::from_str(
            r#"{"method":"touch","params":{"space":"s","gesture":{"kind":"swipe","from":{"x":1,"y":1},"to":{"x":2,"y":2},"steps":0}}}"#,
        )
        .unwrap();
        assert_eq!(invalid.validate().unwrap_err().code, "INVALID_ARGUMENT");

        let act: ActAction = serde_json::from_str(
            r#"{"kind":"touch","gesture":{"kind":"longPress","x":1,"y":1,"ms":500}}"#,
        )
        .unwrap();
        act.validate().unwrap();
        assert_eq!(act.kind_name(), "touch");

        let step: PlanStep = serde_json::from_str(
            r#"{"op":"touch","gesture":{"kind":"swipe","from":{"ref":"${start}"},"to":{"x":1,"y":2}},"as":"swiped"}"#,
        )
        .unwrap();
        step.validate().unwrap();
        assert_eq!(step.op_name(), "touch");
        let variables = BTreeMap::from([("start".to_string(), "r7".to_string())]);
        match step
            .interpolate(&variables)
            .unwrap()
            .to_command("s", None, 1_000)
            .unwrap()
        {
            Command::Touch {
                gesture: TouchGesture::Swipe { from, .. },
                ..
            } => assert_eq!(from.reference.as_deref(), Some("r7")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn map_refs_rewrites_only_refs() {
        let swipe = parse(r#"{"kind":"swipe","from":{"ref":"${a}"},"to":{"x":5,"y":6},"steps":3}"#)
            .unwrap();
        let mapped = swipe.map_refs(|r| Ok(r.replace("${a}", "r9"))).unwrap();
        match mapped {
            TouchGesture::Swipe {
                from, to, steps, ..
            } => {
                assert_eq!(from.reference.as_deref(), Some("r9"));
                assert_eq!((to.x, to.y, to.reference), (Some(5), Some(6), None));
                assert_eq!(steps, 3);
            }
            other => panic!("{other:?}"),
        }
    }
}
