//! Spec 019: what a recording shows of the agent's input, as pure data and pixels.
//!
//! The engine reports every agent input as an [`InputMark`] with the recording clock
//! (milliseconds since `record start`). [`OverlayTimeline`] turns those marks into the
//! [`OverlayScene`] visible at any instant: the eased cursor position, click ripples,
//! drag paths, wheel arrows, touch marks and the key/typing caption. The scene is drawn
//! onto the recorded frames only (never the page, never screenshots) by
//! [`draw_overlay_shapes`]; the caption text is rasterized by the CEF backend.
//!
//! Typed text is captioned through [`typing_caption`]: text typed into a sensitive field
//! or containing a tracked secret is always `•••`, and when the field is unknown only the
//! character count is shown.

use super::*;

use serde::Serialize;
use std::collections::VecDeque;

/// Shortest and longest cursor glide before a pointer action, in milliseconds.
pub const GLIDE_MIN_MS: u64 = 180;
pub const GLIDE_MAX_MS: u64 = 400;
/// Below this distance (px) the cursor jumps: there is nothing to show.
pub const GLIDE_MIN_DISTANCE: f32 = 4.0;
pub const RIPPLE_MS: u64 = 520;
/// Delay of the second ring of a double click.
pub const DOUBLE_CLICK_GAP_MS: u64 = 140;
pub const DRAG_HOLD_MS: u64 = 700;
pub const WHEEL_MS: u64 = 600;
pub const TOUCH_MS: u64 = 450;
pub const CAPTION_MS: u64 = 1_600;
/// Longest typed text shown in a caption, in characters (then `…`).
pub const CAPTION_MAX_TEXT: usize = 28;
/// Bounded history of the timeline (marks older than this are forgotten).
const HISTORY_MS: u64 = 10_000;
const MAX_SEGMENTS: usize = 128;
const MAX_EFFECTS: usize = 64;
/// Distinct captions kept for the sidecar (`overlay.captions`).
pub const MAX_CAPTION_LOG: usize = 64;

/// Duration of the glide from `from` to `to`: proportional to the distance, bounded to
/// [`GLIDE_MIN_MS`]..=[`GLIDE_MAX_MS`]; `0` for a jump shorter than
/// [`GLIDE_MIN_DISTANCE`].
pub fn glide_duration_ms(from: (i32, i32), to: (i32, i32)) -> u64 {
    let distance = distance((from.0 as f32, from.1 as f32), (to.0 as f32, to.1 as f32));
    if distance < GLIDE_MIN_DISTANCE {
        return 0;
    }
    (GLIDE_MIN_MS as f32 + distance * 0.35).clamp(GLIDE_MIN_MS as f32, GLIDE_MAX_MS as f32) as u64
}

/// Ease-in-out cubic on `0..=1` (clamped).
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

fn lerp(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TouchMarkKind {
    Tap,
    LongPress,
    Swipe,
    Pinch,
}

/// One agent input, as the recording shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InputMark {
    /// The cursor moves to a point, gliding for `glide_ms` (0 = jump).
    Move {
        x: i32,
        y: i32,
        glide_ms: u64,
    },
    Click {
        x: i32,
        y: i32,
        button: MouseButton,
        count: u32,
    },
    /// A drag from `from` to `to` that takes `duration_ms`.
    Drag {
        from: (i32, i32),
        to: (i32, i32),
        duration_ms: u64,
    },
    Wheel {
        x: i32,
        y: i32,
        dx: i32,
        dy: i32,
    },
    Touch {
        gesture: TouchMarkKind,
        x: i32,
        y: i32,
        to: Option<(i32, i32)>,
        duration_ms: u64,
    },
    /// Key or typing caption, already redacted ([`typing_caption`], [`key_caption`]).
    Caption {
        text: String,
    },
}
impl InputMark {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Move { .. } => "move",
            Self::Click { .. } => "click",
            Self::Drag { .. } => "drag",
            Self::Wheel { .. } => "wheel",
            Self::Touch { .. } => "touch",
            Self::Caption { .. } => "caption",
        }
    }
}

/// Semantic ink of an overlay shape; the backend maps it to brand tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OverlayInk {
    /// Left click, drag path.
    Primary,
    /// Right click.
    Secondary,
    /// Middle click, wheel.
    Accent,
    /// Touch marks.
    Touch,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "shape", rename_all = "camelCase")]
pub enum OverlayShape {
    Ring {
        x: f32,
        y: f32,
        radius: f32,
        width: f32,
        ink: OverlayInk,
        alpha: f32,
    },
    Disc {
        x: f32,
        y: f32,
        radius: f32,
        ink: OverlayInk,
        alpha: f32,
    },
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        ink: OverlayInk,
        alpha: f32,
    },
}

/// What a recorded frame shows at one instant.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct OverlayScene {
    pub cursor: Option<(i32, i32)>,
    pub shapes: Vec<OverlayShape>,
    pub caption: Option<String>,
}
impl OverlayScene {
    pub fn is_empty(&self) -> bool {
        self.cursor.is_none() && self.shapes.is_empty() && self.caption.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Segment {
    from: (f32, f32),
    to: (f32, f32),
    start: u64,
    duration: u64,
}
impl Segment {
    fn at(&self, t: u64) -> (f32, f32) {
        if self.duration == 0 || t >= self.start + self.duration {
            return self.to;
        }
        let progress = t.saturating_sub(self.start) as f32 / self.duration as f32;
        lerp(self.from, self.to, ease_in_out(progress))
    }
    fn end(&self) -> u64 {
        self.start + self.duration
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Effect {
    start: u64,
    mark: InputMark,
}
impl Effect {
    fn end(&self) -> u64 {
        self.start
            + match &self.mark {
                InputMark::Click { count, .. } if *count > 1 => RIPPLE_MS + DOUBLE_CLICK_GAP_MS,
                InputMark::Click { .. } => RIPPLE_MS,
                InputMark::Drag { duration_ms, .. } => duration_ms + DRAG_HOLD_MS,
                InputMark::Wheel { .. } => WHEEL_MS,
                InputMark::Touch { duration_ms, .. } => duration_ms + TOUCH_MS,
                InputMark::Move { .. } | InputMark::Caption { .. } => 0,
            }
    }
}

/// Marks of one recording turned into the overlay at any instant.
#[derive(Debug, Clone)]
pub struct OverlayTimeline {
    center: (f32, f32),
    segments: VecDeque<Segment>,
    effects: VecDeque<Effect>,
    caption: Option<(String, u64)>,
    captions: Vec<String>,
    counts: std::collections::BTreeMap<&'static str, u64>,
}

impl OverlayTimeline {
    /// `width`x`height` is the recorded size: the first glide starts at its center.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            center: (width as f32 / 2.0, height as f32 / 2.0),
            segments: VecDeque::new(),
            effects: VecDeque::new(),
            caption: None,
            captions: Vec::new(),
            counts: Default::default(),
        }
    }

    /// Cursor position at `t` (ms), `None` before the first pointer mark.
    pub fn cursor_at(&self, t: u64) -> Option<(f32, f32)> {
        self.segments
            .iter()
            .rev()
            .find(|segment| segment.start <= t)
            .map(|segment| segment.at(t))
    }

    /// Adds a mark at `at` (ms). Marks are expected in time order; an older one is
    /// clamped to the latest instant so the cursor never goes back in time.
    pub fn push(&mut self, at: u64, mark: InputMark) {
        *self.counts.entry(mark.kind()).or_default() += 1;
        let at = at.max(self.latest());
        match &mark {
            InputMark::Move { x, y, glide_ms } => {
                self.move_to(at, (*x as f32, *y as f32), *glide_ms);
            }
            InputMark::Click { x, y, .. } | InputMark::Wheel { x, y, .. } => {
                self.move_to(at, (*x as f32, *y as f32), 0);
                self.effect(at, mark);
            }
            InputMark::Drag {
                from,
                to,
                duration_ms,
            } => {
                let from = (from.0 as f32, from.1 as f32);
                let to = (to.0 as f32, to.1 as f32);
                self.move_to(at, from, 0);
                self.segments.push_back(Segment {
                    from,
                    to,
                    start: at,
                    duration: *duration_ms,
                });
                self.effect(at, mark);
            }
            InputMark::Touch { x, y, .. } => {
                // A touch has no cursor: the mark itself shows where the finger went.
                let _ = (x, y);
                self.effect(at, mark);
            }
            InputMark::Caption { text } => {
                if self.captions.last() != Some(text) && self.captions.len() < MAX_CAPTION_LOG {
                    self.captions.push(text.clone());
                }
                self.caption = Some((text.clone(), at));
            }
        }
        self.trim(at);
    }

    fn latest(&self) -> u64 {
        let segment = self.segments.back().map_or(0, |s| s.start);
        let effect = self.effects.back().map_or(0, |e| e.start);
        let caption = self.caption.as_ref().map_or(0, |(_, at)| *at);
        segment.max(effect).max(caption)
    }

    fn move_to(&mut self, at: u64, to: (f32, f32), glide_ms: u64) {
        let from = self.cursor_at(at).unwrap_or(self.center);
        if self.cursor_at(at) == Some(to) && glide_ms == 0 {
            return;
        }
        self.segments.push_back(Segment {
            from,
            to,
            start: at,
            duration: if self.segments.is_empty() && glide_ms == 0 {
                0
            } else {
                glide_ms
            },
        });
    }

    fn effect(&mut self, at: u64, mark: InputMark) {
        self.effects.push_back(Effect { start: at, mark });
    }

    fn trim(&mut self, now: u64) {
        let horizon = now.saturating_sub(HISTORY_MS);
        // Keep the last segment that started before the horizon: it is the position.
        while self.segments.len() > 1
            && (self.segments.len() > MAX_SEGMENTS || self.segments[1].start <= horizon)
        {
            self.segments.pop_front();
        }
        while self
            .effects
            .front()
            .is_some_and(|effect| effect.end() < horizon)
            || self.effects.len() > MAX_EFFECTS
        {
            self.effects.pop_front();
        }
    }

    /// Something moves or fades at `t`: the recorder keeps producing frames even when the
    /// page does not repaint.
    pub fn animating(&self, t: u64) -> bool {
        self.segments
            .iter()
            .any(|segment| segment.duration > 0 && segment.start <= t && t < segment.end())
            || self
                .effects
                .iter()
                .any(|effect| effect.start <= t && t < effect.end())
            || self
                .caption
                .as_ref()
                .is_some_and(|(_, at)| *at <= t && t < at + CAPTION_MS)
    }

    /// The overlay at `t`. `cursor`/`actions` are the `record` options.
    pub fn scene(&self, t: u64, cursor: bool, actions: bool) -> OverlayScene {
        let mut scene = OverlayScene {
            cursor: if cursor {
                self.cursor_at(t)
                    .map(|(x, y)| (x.round() as i32, y.round() as i32))
            } else {
                None
            },
            ..Default::default()
        };
        if !actions {
            return scene;
        }
        for effect in &self.effects {
            if t < effect.start || t >= effect.end() {
                continue;
            }
            effect_shapes(effect, t - effect.start, &mut scene.shapes);
        }
        if let Some((text, at)) = &self.caption
            && *at <= t
            && t < at + CAPTION_MS
        {
            scene.caption = Some(text.clone());
        }
        scene
    }

    /// Distinct captions shown, in order (bounded): the sidecar's redaction evidence.
    pub fn captions(&self) -> &[String] {
        &self.captions
    }

    /// Marks received per kind.
    pub fn counts(&self) -> &std::collections::BTreeMap<&'static str, u64> {
        &self.counts
    }
}

fn fade(elapsed: u64, total: u64) -> f32 {
    1.0 - (elapsed as f32 / total.max(1) as f32).clamp(0.0, 1.0)
}

fn ripple(x: f32, y: f32, elapsed: u64, ink: OverlayInk, shapes: &mut Vec<OverlayShape>) {
    let progress = (elapsed as f32 / RIPPLE_MS as f32).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - progress).powi(2);
    shapes.push(OverlayShape::Ring {
        x,
        y,
        radius: 6.0 + 20.0 * eased,
        width: 3.0,
        ink,
        // Fades late so the ring stays readable while it grows.
        alpha: 0.95 * (1.0 - progress.powi(2)),
    });
    if elapsed < RIPPLE_MS / 3 {
        shapes.push(OverlayShape::Disc {
            x,
            y,
            radius: 5.0,
            ink,
            alpha: 0.6 * fade(elapsed, RIPPLE_MS / 3),
        });
    }
}

fn effect_shapes(effect: &Effect, elapsed: u64, shapes: &mut Vec<OverlayShape>) {
    match &effect.mark {
        InputMark::Click {
            x,
            y,
            button,
            count,
        } => {
            let ink = match button {
                MouseButton::Left => OverlayInk::Primary,
                MouseButton::Right => OverlayInk::Secondary,
                MouseButton::Middle => OverlayInk::Accent,
            };
            let (x, y) = (*x as f32, *y as f32);
            if elapsed < RIPPLE_MS {
                ripple(x, y, elapsed, ink, shapes);
            }
            if *count > 1 && elapsed >= DOUBLE_CLICK_GAP_MS {
                ripple(x, y, elapsed - DOUBLE_CLICK_GAP_MS, ink, shapes);
            }
            if *button == MouseButton::Right && elapsed < RIPPLE_MS {
                // A right click also leaves a small square-ish double ring.
                shapes.push(OverlayShape::Ring {
                    x,
                    y,
                    radius: 3.5,
                    width: 2.0,
                    ink,
                    alpha: fade(elapsed, RIPPLE_MS),
                });
            }
        }
        InputMark::Drag {
            from,
            to,
            duration_ms,
        } => {
            let from = (from.0 as f32, from.1 as f32);
            let to = (to.0 as f32, to.1 as f32);
            let progress = if *duration_ms == 0 {
                1.0
            } else {
                (elapsed as f32 / *duration_ms as f32).clamp(0.0, 1.0)
            };
            let alpha = if elapsed <= *duration_ms {
                0.9
            } else {
                0.9 * fade(elapsed - duration_ms, DRAG_HOLD_MS)
            };
            shapes.push(OverlayShape::Line {
                from,
                to: lerp(from, to, ease_in_out(progress)),
                width: 3.0,
                ink: OverlayInk::Primary,
                alpha,
            });
            shapes.push(OverlayShape::Disc {
                x: from.0,
                y: from.1,
                radius: 5.0,
                ink: OverlayInk::Primary,
                alpha,
            });
            if progress >= 1.0 {
                shapes.push(OverlayShape::Ring {
                    x: to.0,
                    y: to.1,
                    radius: 8.0,
                    width: 3.0,
                    ink: OverlayInk::Primary,
                    alpha,
                });
            }
        }
        InputMark::Wheel { x, y, dx, dy } => {
            let (x, y) = (*x as f32, *y as f32);
            // Positive wheel deltaY scrolls up (CEF convention): the arrow points where
            // the content moves the viewport.
            let (mut ux, mut uy) = (-(*dx as f32), -(*dy as f32));
            let norm = (ux * ux + uy * uy).sqrt();
            if norm > 0.0 {
                ux /= norm;
                uy /= norm;
            } else {
                uy = 1.0;
            }
            let alpha = 0.95 * fade(elapsed, WHEEL_MS);
            let shift = 6.0 * (elapsed as f32 / WHEEL_MS as f32);
            let base = (x + ux * (14.0 + shift), y + uy * (14.0 + shift));
            let tip = (base.0 + ux * 18.0, base.1 + uy * 18.0);
            let (px, py) = (-uy, ux);
            let ink = OverlayInk::Accent;
            shapes.push(OverlayShape::Line {
                from: base,
                to: tip,
                width: 3.0,
                ink,
                alpha,
            });
            for side in [-1.0, 1.0] {
                shapes.push(OverlayShape::Line {
                    from: tip,
                    to: (
                        tip.0 - ux * 8.0 + px * 7.0 * side,
                        tip.1 - uy * 8.0 + py * 7.0 * side,
                    ),
                    width: 3.0,
                    ink,
                    alpha,
                });
            }
        }
        InputMark::Touch {
            gesture,
            x,
            y,
            to,
            duration_ms,
        } => {
            let start = (*x as f32, *y as f32);
            let held = elapsed <= *duration_ms;
            let alpha = if held {
                0.55
            } else {
                0.55 * fade(elapsed - duration_ms, TOUCH_MS)
            };
            let position = match to {
                Some(to) if *duration_ms > 0 => {
                    let p = (elapsed as f32 / *duration_ms as f32).clamp(0.0, 1.0);
                    lerp(start, (to.0 as f32, to.1 as f32), p)
                }
                Some(to) => (to.0 as f32, to.1 as f32),
                None => start,
            };
            if let Some(to) = to {
                shapes.push(OverlayShape::Line {
                    from: start,
                    to: if held {
                        position
                    } else {
                        (to.0 as f32, to.1 as f32)
                    },
                    width: 4.0,
                    ink: OverlayInk::Touch,
                    alpha,
                });
            }
            let radius = match gesture {
                TouchMarkKind::LongPress if held => {
                    12.0 + 8.0 * (elapsed as f32 / (*duration_ms).max(1) as f32)
                }
                _ => 14.0,
            };
            shapes.push(OverlayShape::Disc {
                x: position.0,
                y: position.1,
                radius,
                ink: OverlayInk::Touch,
                alpha,
            });
        }
        InputMark::Move { .. } | InputMark::Caption { .. } => {}
    }
}

/// Caption language: `LC_ALL` > `LC_MESSAGES` > `LANG`; English only when it says so,
/// otherwise Spanish (the project's default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CaptionLocale {
    #[default]
    Es,
    En,
}
pub fn caption_locale(
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
) -> CaptionLocale {
    let value = [lc_all, lc_messages, lang]
        .into_iter()
        .flatten()
        .find(|value| !value.is_empty());
    match value {
        Some(value) if value.to_ascii_lowercase().starts_with("en") => CaptionLocale::En,
        _ => CaptionLocale::Es,
    }
}

/// How much of typed text a caption may show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TypedReveal {
    /// The text itself (truncated).
    Visible,
    /// `•••`: a sensitive field or a tracked secret.
    Masked,
    /// Only the character count: the field is unknown.
    CountOnly,
}

/// Decide what a typing caption may reveal. Sensitive or secret-bearing text is always
/// masked; without a known target only the count is shown.
pub fn typed_reveal(target_known: bool, sensitive: bool, contains_secret: bool) -> TypedReveal {
    if sensitive || contains_secret {
        TypedReveal::Masked
    } else if !target_known {
        TypedReveal::CountOnly
    } else {
        TypedReveal::Visible
    }
}

/// Caption of a `type`/`fill`.
pub fn typing_caption(locale: CaptionLocale, text: &str, reveal: TypedReveal) -> String {
    let verb = match locale {
        CaptionLocale::Es => "Escribiendo",
        CaptionLocale::En => "Typing",
    };
    let count = text.chars().count();
    match reveal {
        TypedReveal::Masked => format!("{verb} •••"),
        TypedReveal::CountOnly => match (locale, count) {
            (CaptionLocale::Es, 1) => format!("{verb} (1 carácter)"),
            (CaptionLocale::Es, n) => format!("{verb} ({n} caracteres)"),
            (CaptionLocale::En, 1) => format!("{verb} (1 character)"),
            (CaptionLocale::En, n) => format!("{verb} ({n} characters)"),
        },
        TypedReveal::Visible => {
            let mut shown: String = text
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(CAPTION_MAX_TEXT)
                .collect();
            if count > CAPTION_MAX_TEXT {
                shown.pop();
                shown.push('…');
            }
            match locale {
                CaptionLocale::Es => format!("{verb} «{shown}»"),
                CaptionLocale::En => format!("{verb} “{shown}”"),
            }
        }
    }
}

/// Caption of a `press` chord: `Enter`, `Ctrl+A`, `Ctrl+Shift+Tab` (tokens normalized).
pub fn key_caption(key: &str) -> String {
    key.split('+')
        .map(|token| match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Ctrl".to_string(),
            "shift" => "Shift".to_string(),
            "alt" | "option" => "Alt".to_string(),
            "meta" | "cmd" | "command" | "super" => "Meta".to_string(),
            _ if token.chars().count() == 1 => token.to_uppercase(),
            _ => {
                let mut chars = token.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().chain(chars).collect(),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Caption of a `clear`.
pub fn clear_caption(locale: CaptionLocale) -> String {
    match locale {
        CaptionLocale::Es => "Borrando el campo".to_string(),
        CaptionLocale::En => "Clearing the field".to_string(),
    }
}

/// Sizes and colors of the overlay, already in the buffer's byte order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayPalette {
    pub primary: Rgb,
    pub secondary: Rgb,
    pub accent: Rgb,
    pub touch: Rgb,
    /// Thin outline under every shape so it reads on any page.
    pub halo: Rgb,
}
impl OverlayPalette {
    pub fn ink(&self, ink: OverlayInk) -> Rgb {
        match ink {
            OverlayInk::Primary => self.primary,
            OverlayInk::Secondary => self.secondary,
            OverlayInk::Accent => self.accent,
            OverlayInk::Touch => self.touch,
        }
    }
    /// Red and blue swapped (BGRA buffers).
    pub fn swapped(self) -> Self {
        let swap = |c: Rgb| Rgb::new(c.b, c.g, c.r);
        Self {
            primary: swap(self.primary),
            secondary: swap(self.secondary),
            accent: swap(self.accent),
            touch: swap(self.touch),
            halo: swap(self.halo),
        }
    }
}

/// Alpha-blend `color` at `coverage` (0..=1) into one 4-byte pixel (alpha left opaque).
pub fn blend_pixel(
    buffer: &mut [u8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    color: Rgb,
    coverage: f32,
) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 || coverage <= 0.0 {
        return;
    }
    let a = coverage.min(1.0);
    let offset = ((y as u32 * width + x as u32) * 4) as usize;
    let Some(pixel) = buffer.get_mut(offset..offset + 4) else {
        return;
    };
    for (channel, value) in pixel.iter_mut().zip([color.r, color.g, color.b]) {
        *channel = (*channel as f32 * (1.0 - a) + value as f32 * a).round() as u8;
    }
    pixel[3] = 255;
}

fn distance_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let length = vx * vx + vy * vy;
    let t = if length == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / length).clamp(0.0, 1.0)
    };
    distance(p, (a.0 + vx * t, a.1 + vy * t))
}

/// Signed coverage of one shape at a pixel center, widened by `grow` px (halo pass).
fn coverage(shape: &OverlayShape, p: (f32, f32), grow: f32) -> f32 {
    let edge = |inside: f32| (inside + 0.5).clamp(0.0, 1.0);
    match *shape {
        OverlayShape::Ring {
            x,
            y,
            radius,
            width,
            ..
        } => edge(width / 2.0 + grow - (distance(p, (x, y)) - radius).abs()),
        OverlayShape::Disc { x, y, radius, .. } => edge(radius + grow - distance(p, (x, y))),
        OverlayShape::Line {
            from, to, width, ..
        } => edge(width / 2.0 + grow - distance_to_segment(p, from, to)),
    }
}

fn bounds(shape: &OverlayShape, pad: f32) -> (f32, f32, f32, f32) {
    match *shape {
        OverlayShape::Ring {
            x,
            y,
            radius,
            width,
            ..
        } => {
            let r = radius + width + pad;
            (x - r, y - r, x + r, y + r)
        }
        OverlayShape::Disc { x, y, radius, .. } => {
            let r = radius + pad;
            (x - r, y - r, x + r, y + r)
        }
        OverlayShape::Line {
            from, to, width, ..
        } => (
            from.0.min(to.0) - width - pad,
            from.1.min(to.1) - width - pad,
            from.0.max(to.0) + width + pad,
            from.1.max(to.1) + width + pad,
        ),
    }
}

/// Draw the shapes onto a 4-byte-per-pixel buffer (RGBA, or BGRA with a swapped
/// palette), antialiased, each over a light halo. Returns the painted pixel count.
pub fn draw_overlay_shapes(
    buffer: &mut [u8],
    width: u32,
    height: u32,
    shapes: &[OverlayShape],
    palette: OverlayPalette,
) -> usize {
    const HALO: f32 = 1.5;
    let mut painted = 0;
    for shape in shapes {
        let (ink, alpha) = match *shape {
            OverlayShape::Ring { ink, alpha, .. }
            | OverlayShape::Disc { ink, alpha, .. }
            | OverlayShape::Line { ink, alpha, .. } => (ink, alpha.clamp(0.0, 1.0)),
        };
        if alpha <= 0.01 {
            continue;
        }
        let (x0, y0, x1, y1) = bounds(shape, HALO + 1.0);
        let x0 = x0.floor().max(0.0) as i32;
        let y0 = y0.floor().max(0.0) as i32;
        let x1 = (x1.ceil() as i32).min(width as i32 - 1);
        let y1 = (y1.ceil() as i32).min(height as i32 - 1);
        let color = palette.ink(ink);
        for py in y0..=y1 {
            for px in x0..=x1 {
                let p = (px as f32 + 0.5, py as f32 + 0.5);
                let inner = coverage(shape, p, 0.0);
                let outer = coverage(shape, p, HALO);
                if outer <= 0.0 {
                    continue;
                }
                // Halo only where the ink does not cover the pixel.
                let halo = (outer - inner).max(0.0) * alpha * 0.7;
                blend_pixel(buffer, width, height, px, py, palette.halo, halo);
                if inner > 0.0 {
                    blend_pixel(buffer, width, height, px, py, color, inner * alpha);
                    painted += 1;
                }
            }
        }
    }
    painted
}

/// Caption box at the bottom center: `(x, y, width, height)` for a text of
/// `text_width`x`text_height`, padded and kept inside the frame.
pub fn caption_rect(
    frame_width: u32,
    frame_height: u32,
    text_width: u32,
    text_height: u32,
) -> (i32, i32, u32, u32) {
    let pad_x = 14;
    let pad_y = 8;
    let width = (text_width + 2 * pad_x).min(frame_width.saturating_sub(16).max(1));
    let height = (text_height + 2 * pad_y).min(frame_height.max(1));
    let margin = (frame_height / 18).clamp(12, 40);
    let x = (frame_width as i32 - width as i32) / 2;
    let y = (frame_height as i32 - height as i32 - margin as i32).max(0);
    (x, y, width, height)
}

/// Fill a rounded rectangle (antialiased corners) at `alpha`.
#[allow(clippy::too_many_arguments)]
pub fn fill_rounded_rect(
    buffer: &mut [u8],
    width: u32,
    height: u32,
    rect: (i32, i32, u32, u32),
    radius: f32,
    color: Rgb,
    alpha: f32,
) {
    let (rx, ry, rw, rh) = rect;
    let (left, top) = (rx as f32, ry as f32);
    let (right, bottom) = (left + rw as f32, top + rh as f32);
    let radius = radius.min(rw as f32 / 2.0).min(rh as f32 / 2.0);
    for py in ry.max(0)..(ry + rh as i32).min(height as i32) {
        for px in rx.max(0)..(rx + rw as i32).min(width as i32) {
            let p = (px as f32 + 0.5, py as f32 + 0.5);
            let cx = p.0.clamp(left + radius, right - radius);
            let cy = p.1.clamp(top + radius, bottom - radius);
            let inside = (radius - distance(p, (cx, cy)) + 0.5).clamp(0.0, 1.0);
            blend_pixel(buffer, width, height, px, py, color, inside * alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s019_glide_is_bounded_and_eased() {
        assert_eq!(glide_duration_ms((10, 10), (12, 11)), 0);
        assert_eq!(glide_duration_ms((0, 0), (10, 0)), GLIDE_MIN_MS + 3);
        assert_eq!(glide_duration_ms((0, 0), (5_000, 5_000)), GLIDE_MAX_MS);
        let mid = glide_duration_ms((0, 0), (300, 400));
        assert!((GLIDE_MIN_MS..=GLIDE_MAX_MS).contains(&mid), "{mid}");
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6);
        assert!(ease_in_out(0.1) < 0.1 && ease_in_out(0.9) > 0.9);
        assert_eq!(ease_in_out(-1.0), 0.0);
        assert_eq!(ease_in_out(2.0), 1.0);
    }

    #[test]
    fn s019_cursor_glides_from_the_center_then_between_targets() {
        let mut timeline = OverlayTimeline::new(1000, 600);
        assert_eq!(timeline.cursor_at(0), None);
        timeline.push(
            100,
            InputMark::Move {
                x: 900,
                y: 300,
                glide_ms: 300,
            },
        );
        assert_eq!(timeline.cursor_at(50), None);
        assert_eq!(timeline.cursor_at(100), Some((500.0, 300.0)));
        let mid = timeline.cursor_at(250).unwrap();
        assert!((mid.0 - 700.0).abs() < 1.0, "{mid:?}");
        assert_eq!(timeline.cursor_at(400), Some((900.0, 300.0)));
        assert!(timeline.animating(250) && !timeline.animating(401));
        // A second glide starts where the cursor is, even mid-way.
        timeline.push(
            300,
            InputMark::Move {
                x: 100,
                y: 300,
                glide_ms: 200,
            },
        );
        let start = timeline.cursor_at(300).unwrap();
        assert!(start.0 > 700.0 && start.0 < 900.0, "{start:?}");
        assert_eq!(timeline.cursor_at(500), Some((100.0, 300.0)));
        // Monotonic: the trajectory never jumps back across the target.
        let xs: Vec<f32> = (300..=500)
            .step_by(20)
            .map(|t| timeline.cursor_at(t).unwrap().0)
            .collect();
        assert!(xs.windows(2).all(|w| w[1] <= w[0]), "{xs:?}");
    }

    #[test]
    fn s019_a_first_click_without_glide_places_the_cursor() {
        let mut timeline = OverlayTimeline::new(800, 600);
        timeline.push(
            0,
            InputMark::Click {
                x: 40,
                y: 50,
                button: MouseButton::Left,
                count: 1,
            },
        );
        assert_eq!(timeline.cursor_at(0), Some((40.0, 50.0)));
        let scene = timeline.scene(100, true, true);
        assert_eq!(scene.cursor, Some((40, 50)));
        assert!(matches!(
            scene.shapes[0],
            OverlayShape::Ring {
                ink: OverlayInk::Primary,
                ..
            }
        ));
        assert!(timeline.scene(RIPPLE_MS + 1, true, true).shapes.is_empty());
        // Options: no cursor, no actions.
        assert_eq!(timeline.scene(100, false, true).cursor, None);
        assert!(timeline.scene(100, true, false).shapes.is_empty());
    }

    #[test]
    fn s019_click_kinds_are_distinguishable() {
        let ring_count = |button, count| {
            let mut timeline = OverlayTimeline::new(800, 600);
            timeline.push(
                0,
                InputMark::Click {
                    x: 100,
                    y: 100,
                    button,
                    count,
                },
            );
            let scene = timeline.scene(DOUBLE_CLICK_GAP_MS + 20, true, true);
            let inks: Vec<OverlayInk> = scene
                .shapes
                .iter()
                .filter_map(|shape| match shape {
                    OverlayShape::Ring { ink, .. } => Some(*ink),
                    _ => None,
                })
                .collect();
            inks
        };
        assert_eq!(ring_count(MouseButton::Left, 1), vec![OverlayInk::Primary]);
        assert_eq!(ring_count(MouseButton::Left, 2).len(), 2);
        let right = ring_count(MouseButton::Right, 1);
        assert!(right.len() == 2 && right.iter().all(|ink| *ink == OverlayInk::Secondary));
        assert_eq!(ring_count(MouseButton::Middle, 1), vec![OverlayInk::Accent]);
    }

    #[test]
    fn s019_drag_wheel_and_touch_marks() {
        let mut timeline = OverlayTimeline::new(800, 600);
        timeline.push(
            0,
            InputMark::Drag {
                from: (10, 10),
                to: (210, 10),
                duration_ms: 200,
            },
        );
        let mid = timeline.scene(100, true, true);
        let OverlayShape::Line { to, .. } = mid.shapes[0] else {
            panic!("line expected: {mid:?}");
        };
        assert!((to.0 - 110.0).abs() < 1.0, "{to:?}");
        assert!((mid.cursor.unwrap().0 - 110).abs() <= 1);
        assert_eq!(timeline.cursor_at(200), Some((210.0, 10.0)));
        assert!(timeline.animating(200 + DRAG_HOLD_MS - 1));
        assert!(!timeline.animating(200 + DRAG_HOLD_MS));

        let mut wheel = OverlayTimeline::new(800, 600);
        wheel.push(
            0,
            InputMark::Wheel {
                x: 400,
                y: 300,
                dx: 0,
                dy: -120,
            },
        );
        let shapes = wheel.scene(10, true, true).shapes;
        assert_eq!(shapes.len(), 3);
        // deltaY < 0 scrolls down: the arrow points down (y grows).
        let OverlayShape::Line { from, to, .. } = shapes[0] else {
            panic!("{shapes:?}");
        };
        assert!(to.1 > from.1);

        let mut touch = OverlayTimeline::new(800, 600);
        touch.push(
            0,
            InputMark::Touch {
                gesture: TouchMarkKind::Tap,
                x: 50,
                y: 60,
                to: None,
                duration_ms: 0,
            },
        );
        let scene = touch.scene(10, true, true);
        assert_eq!(scene.cursor, None, "touch never moves the mouse cursor");
        assert!(matches!(
            scene.shapes[0],
            OverlayShape::Disc {
                ink: OverlayInk::Touch,
                ..
            }
        ));
        assert!(!touch.animating(TOUCH_MS));
    }

    #[test]
    fn s019_captions_replace_each_other_and_are_logged_once() {
        let mut timeline = OverlayTimeline::new(800, 600);
        timeline.push(
            0,
            InputMark::Caption {
                text: "Enter".into(),
            },
        );
        timeline.push(
            10,
            InputMark::Caption {
                text: "Enter".into(),
            },
        );
        timeline.push(
            500,
            InputMark::Caption {
                text: "Ctrl+A".into(),
            },
        );
        assert_eq!(
            timeline.scene(600, true, true).caption.as_deref(),
            Some("Ctrl+A")
        );
        assert_eq!(timeline.scene(500 + CAPTION_MS, true, true).caption, None);
        assert_eq!(timeline.captions(), ["Enter", "Ctrl+A"]);
        assert_eq!(timeline.counts()["caption"], 3);
        // Out-of-order marks are clamped forward.
        timeline.push(
            100,
            InputMark::Move {
                x: 1,
                y: 1,
                glide_ms: 0,
            },
        );
        assert_eq!(timeline.cursor_at(499), None);
        assert_eq!(timeline.cursor_at(500), Some((1.0, 1.0)));
    }

    #[test]
    fn s019_history_is_bounded() {
        let mut timeline = OverlayTimeline::new(800, 600);
        for n in 0..1_000u64 {
            timeline.push(
                n * 50,
                InputMark::Click {
                    x: (n % 700) as i32,
                    y: 5,
                    button: MouseButton::Left,
                    count: 1,
                },
            );
        }
        assert!(timeline.segments.len() <= MAX_SEGMENTS);
        assert!(timeline.effects.len() <= MAX_EFFECTS);
        assert_eq!(
            timeline.cursor_at(49_950),
            Some((((999 % 700) as f32), 5.0))
        );
    }

    #[test]
    fn s019_typed_text_is_masked_or_counted_when_sensitive_or_unknown() {
        use CaptionLocale::*;
        assert_eq!(typed_reveal(true, false, false), TypedReveal::Visible);
        assert_eq!(typed_reveal(true, true, false), TypedReveal::Masked);
        assert_eq!(typed_reveal(true, false, true), TypedReveal::Masked);
        assert_eq!(typed_reveal(false, false, true), TypedReveal::Masked);
        assert_eq!(typed_reveal(false, false, false), TypedReveal::CountOnly);
        let secret = "hunter2-very-secret";
        let masked = typing_caption(Es, secret, TypedReveal::Masked);
        assert_eq!(masked, "Escribiendo •••");
        assert!(!masked.contains("hunter"));
        assert_eq!(
            typing_caption(En, secret, TypedReveal::Masked),
            "Typing •••"
        );
        assert_eq!(
            typing_caption(Es, "hola", TypedReveal::CountOnly),
            "Escribiendo (4 caracteres)"
        );
        assert_eq!(
            typing_caption(Es, "a", TypedReveal::CountOnly),
            "Escribiendo (1 carácter)"
        );
        assert_eq!(
            typing_caption(En, "ab", TypedReveal::CountOnly),
            "Typing (2 characters)"
        );
        assert_eq!(
            typing_caption(Es, "hola\nmundo", TypedReveal::Visible),
            "Escribiendo «hola mundo»"
        );
        assert_eq!(
            typing_caption(En, "hi", TypedReveal::Visible),
            "Typing “hi”"
        );
        let long = typing_caption(Es, &"x".repeat(40), TypedReveal::Visible);
        assert!(
            long.ends_with("…»")
                && long.chars().filter(|c| *c == 'x').count() == CAPTION_MAX_TEXT - 1
        );
    }

    #[test]
    fn s019_key_captions_and_locale() {
        assert_eq!(key_caption("Enter"), "Enter");
        assert_eq!(key_caption("ctrl+a"), "Ctrl+A");
        assert_eq!(key_caption("Control+Shift+tab"), "Ctrl+Shift+Tab");
        assert_eq!(key_caption("meta+k"), "Meta+K");
        assert_eq!(caption_locale(None, None, None), CaptionLocale::Es);
        assert_eq!(
            caption_locale(None, None, Some("en_US.UTF-8")),
            CaptionLocale::En
        );
        assert_eq!(
            caption_locale(Some("es_ES.UTF-8"), None, Some("en_US")),
            CaptionLocale::Es
        );
        assert_eq!(
            caption_locale(Some(""), Some("en_GB"), None),
            CaptionLocale::En
        );
        assert_eq!(
            caption_locale(None, None, Some("C.UTF-8")),
            CaptionLocale::Es
        );
        assert_eq!(clear_caption(CaptionLocale::En), "Clearing the field");
    }

    fn palette() -> OverlayPalette {
        OverlayPalette {
            primary: Rgb::new(0x23, 0x6F, 0x7A),
            secondary: Rgb::new(0xD6, 0xAE, 0x60),
            accent: Rgb::new(0x28, 0x5F, 0x99),
            touch: Rgb::new(0xD6, 0xAE, 0x60),
            halo: Rgb::new(0xF6, 0xF8, 0xF7),
        }
    }

    #[test]
    fn s019_shapes_paint_antialiased_inside_the_frame_only() {
        let (w, h) = (64u32, 48u32);
        let mut buffer = vec![0u8; (w * h * 4) as usize];
        let ring = OverlayShape::Ring {
            x: 32.0,
            y: 24.0,
            radius: 10.0,
            width: 3.0,
            ink: OverlayInk::Primary,
            alpha: 1.0,
        };
        let painted = draw_overlay_shapes(&mut buffer, w, h, &[ring], palette());
        assert!(painted > 40, "{painted}");
        let at = |buffer: &[u8], x: u32, y: u32| {
            let o = ((y * w + x) * 4) as usize;
            [buffer[o], buffer[o + 1], buffer[o + 2]]
        };
        assert_eq!(at(&buffer, 42, 24), [0x23, 0x6F, 0x7A]);
        assert_eq!(
            at(&buffer, 32, 24),
            [0, 0, 0],
            "a ring leaves its center untouched"
        );
        // Off-frame shapes never panic nor paint.
        let mut small = vec![0u8; 16];
        let off = OverlayShape::Disc {
            x: -50.0,
            y: -50.0,
            radius: 5.0,
            ink: OverlayInk::Touch,
            alpha: 1.0,
        };
        assert_eq!(draw_overlay_shapes(&mut small, 2, 2, &[off], palette()), 0);
        // Swapped palettes write BGRA.
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        draw_overlay_shapes(&mut bgra, w, h, &[ring], palette().swapped());
        assert_eq!(at(&bgra, 42, 24), [0x7A, 0x6F, 0x23]);
    }

    #[test]
    fn s019_caption_box_sits_at_the_bottom_center() {
        let (x, y, w, h) = caption_rect(1280, 800, 200, 20);
        assert_eq!((w, h), (228, 36));
        assert_eq!(x, (1280 - 228) / 2);
        assert!(y + h as i32 <= 800 - 12 && y > 600);
        let tiny = caption_rect(40, 20, 500, 30);
        assert!(tiny.2 <= 40 && tiny.1 >= 0);
        let mut buffer = vec![0u8; 40 * 20 * 4];
        fill_rounded_rect(
            &mut buffer,
            40,
            20,
            (0, 0, 40, 20),
            6.0,
            Rgb::new(9, 9, 9),
            1.0,
        );
        assert_eq!(
            &buffer[(10 * 40 + 20) * 4..(10 * 40 + 20) * 4 + 3],
            &[9, 9, 9]
        );
        assert_eq!(&buffer[0..3], &[0, 0, 0], "corners stay rounded");
    }
}
