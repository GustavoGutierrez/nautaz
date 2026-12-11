//! Spec 054: pure model of the agent activity glow (TDD).
//!
//! The glow is a window-only overlay over a page panel while an agent controls that space:
//! a luminous halo along the four edges that flows, breathes and reaches inward, over a
//! stable matrix of faint micro-dots. It is painted by the window after the page texture
//! (`agent_glow.rs`, a wgpu paint callback); the OSR frame never contains it, so
//! `screenshot`, `record`, evidence frames and `expect` visual are untouched.
//!
//! This module owns everything that is decided rather than drawn:
//! - [`GlowConfig`]: the `agent_activity_glow` preferences (one-to-one with the JSON the
//!   person edits), defaults from `nautaz_theme::AGENT_GLOW`, lenient parsing (a bad value
//!   falls back to its default with a warning), patches and serialization;
//! - [`agent_in_control`]: when a space counts as controlled by an agent;
//! - [`Fade`]: the enter/exit envelope;
//! - [`glow_frame`]: the halo's control curves at a time (organic, linear or still);
//! - [`uniform`]: the exact values the shader receives (colors come only from the config).

use nautaz_theme::{AGENT_GLOW, Rgb};
use serde_json::{Map, Value, json};
use std::f64::consts::TAU;

/// Key of the object in `desktop.json`.
pub const CONFIG_KEY: &str = "agent_activity_glow";
/// An agent's last change keeps the glow on this long (no command = it let go).
pub const AGENT_HOLD_MS: u64 = 8_000;
/// Control points of the halo along the perimeter (the shader's arrays hold this many).
pub const POINTS: usize = 32;

/// Accepted ranges (inclusive). Units: px are logical points, durations are ms.
pub const INTENSITY: (f64, f64) = (0.0, 1.0);
pub const BLUR_RADIUS: (f64, f64) = (0.0, 200.0);
pub const SPREAD: (f64, f64) = (0.0, 400.0);
pub const DOT_SIZE: (f64, f64) = (0.5, 8.0);
pub const DOT_SPACING: (f64, f64) = (2.0, 64.0);
pub const OPACITY: (f64, f64) = (0.0, 1.0);
pub const FLOW_MS: (f64, f64) = (500.0, 60_000.0);
pub const BREATHING_MS: (f64, f64) = (500.0, 30_000.0);
pub const FADE_MS: (f64, f64) = (0.0, 10_000.0);
pub const LIGHT_THRESHOLD: (f64, f64) = (0.0, 1.0);
/// Half-width of the band around `light_threshold` where a page keeps its previous answer.
pub const LIGHT_HYSTERESIS: f32 = 0.05;
/// How often the page under a glowing space is re-measured (only while it glows).
pub const LUMA_EVERY_MS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlowColors {
    pub primary: Rgb,
    pub secondary: Rgb,
    pub ambient: Rgb,
    pub dots: Rgb,
    /// Dots over a light page (adaptive contrast).
    pub dots_on_light: Rgb,
    pub highlight: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HaloConfig {
    pub enabled: bool,
    pub intensity: f32,
    pub blur_radius: f32,
    pub spread: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DotConfig {
    pub enabled: bool,
    pub size: f32,
    pub spacing: f32,
    pub opacity: f32,
    /// Opacity of the dots over a light page (with `adaptive_contrast`): thin dark dots
    /// on white need more ink than light dots on a dark page to read the same.
    pub opacity_on_light: f32,
    /// Switch the dots (and the halo crests) to darker colors over light pages.
    pub adaptive_contrast: bool,
    /// Page luma (0–1, perceptual) from which a page counts as light.
    pub light_threshold: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationConfig {
    pub flow_duration_ms: u32,
    pub breathing_duration_ms: u32,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub organic_motion: bool,
}

/// The `agent_activity_glow` preferences.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlowConfig {
    pub enabled: bool,
    pub colors: GlowColors,
    pub glow: HaloConfig,
    pub dot_matrix: DotConfig,
    pub animation: AnimationConfig,
    pub respect_reduced_motion: bool,
}

impl Default for GlowConfig {
    fn default() -> Self {
        GlowConfig {
            enabled: true,
            colors: GlowColors {
                primary: AGENT_GLOW.primary,
                secondary: AGENT_GLOW.secondary,
                ambient: AGENT_GLOW.ambient,
                dots: AGENT_GLOW.dots,
                dots_on_light: AGENT_GLOW.dots_on_light,
                highlight: AGENT_GLOW.highlight,
            },
            glow: HaloConfig {
                enabled: true,
                intensity: 1.0,
                blur_radius: 48.0,
                spread: 160.0,
            },
            dot_matrix: DotConfig {
                enabled: true,
                size: 1.4,
                spacing: 6.0,
                opacity: 0.4,
                opacity_on_light: 0.4,
                adaptive_contrast: true,
                light_threshold: 0.6,
            },
            animation: AnimationConfig {
                flow_duration_ms: 6000,
                breathing_duration_ms: 3000,
                fade_in_ms: 500,
                fade_out_ms: 700,
                organic_motion: true,
            },
            respect_reduced_motion: true,
        }
    }
}

/// `#RRGGBB` (uppercase).
pub fn hex(color: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
}

/// `#RRGGBB` or `#RGB`, case-insensitive (the same rule as the report brand editor).
pub fn parse_color(text: &str) -> Option<Rgb> {
    crate::report_brands_model::parse_hex(text).map(|[r, g, b]| Rgb::new(r, g, b))
}

/// Reads fields of one JSON object, falling back to defaults with a warning.
struct Reader<'a, 'w> {
    object: Option<&'a Map<String, Value>>,
    path: &'a str,
    warnings: &'w mut Vec<String>,
}

impl<'a, 'w> Reader<'a, 'w> {
    fn new(value: Option<&'a Value>, path: &'a str, warnings: &'w mut Vec<String>) -> Self {
        let object = match value {
            None => None,
            Some(Value::Object(object)) => Some(object),
            Some(other) => {
                warnings.push(format!(
                    "{path} must be an object, got {other}; using defaults"
                ));
                None
            }
        };
        if let Some(object) = object {
            for key in object.keys() {
                if !known(path, key) {
                    warnings.push(format!("{path}.{key} is not a known setting; ignored"));
                }
            }
        }
        Reader {
            object,
            path,
            warnings,
        }
    }

    fn child(&self, key: &str) -> Option<&'a Value> {
        self.object.and_then(|o| o.get(key))
    }

    fn bool(&mut self, key: &str, default: bool) -> bool {
        match self.child(key) {
            None => default,
            Some(Value::Bool(b)) => *b,
            Some(other) => {
                self.warnings.push(format!(
                    "{}.{key} must be true or false, got {other}; using {default}",
                    self.path
                ));
                default
            }
        }
    }

    fn number(&mut self, key: &str, (min, max): (f64, f64), default: f64) -> f64 {
        match self.child(key) {
            None => default,
            Some(value) => match value.as_f64() {
                Some(n) if n.is_finite() && (min..=max).contains(&n) => n,
                _ => {
                    self.warnings.push(format!(
                        "{}.{key} must be a number from {min} to {max}, got {value}; using {default}",
                        self.path
                    ));
                    default
                }
            },
        }
    }

    fn color(&mut self, key: &str, default: Rgb) -> Rgb {
        match self.child(key) {
            None => default,
            Some(value) => match value.as_str().and_then(parse_color) {
                Some(color) => color,
                None => {
                    self.warnings.push(format!(
                        "{}.{key} must be a #RRGGBB color, got {value}; using {}",
                        self.path,
                        hex(default)
                    ));
                    default
                }
            },
        }
    }
}

fn known(path: &str, key: &str) -> bool {
    let keys: &[&str] = match path.rsplit('.').next().unwrap_or(path) {
        CONFIG_KEY => &[
            "enabled",
            "colors",
            "glow",
            "dot_matrix",
            "animation",
            "respect_reduced_motion",
        ],
        "colors" => &[
            "primary",
            "secondary",
            "ambient",
            "dots",
            "dots_on_light",
            "highlight",
        ],
        "glow" => &["enabled", "intensity", "blur_radius", "spread"],
        "dot_matrix" => &[
            "enabled",
            "size",
            "spacing",
            "opacity",
            "opacity_on_light",
            "adaptive_contrast",
            "light_threshold",
        ],
        "animation" => &[
            "flow_duration_ms",
            "breathing_duration_ms",
            "fade_in_ms",
            "fade_out_ms",
            "organic_motion",
        ],
        _ => return true,
    };
    keys.contains(&key)
}

impl GlowConfig {
    /// Parses the `agent_activity_glow` object. Never fails: every bad or out-of-range
    /// value becomes its default and adds a warning (the window never refuses to open).
    pub fn parse(value: &Value, warnings: &mut Vec<String>) -> GlowConfig {
        let d = GlowConfig::default();
        let mut root = Reader::new(Some(value), CONFIG_KEY, warnings);
        let enabled = root.bool("enabled", d.enabled);
        let respect_reduced_motion = root.bool("respect_reduced_motion", d.respect_reduced_motion);
        let (colors_v, glow_v, dots_v, anim_v) = (
            root.child("colors"),
            root.child("glow"),
            root.child("dot_matrix"),
            root.child("animation"),
        );
        let path = format!("{CONFIG_KEY}.colors");
        let mut c = Reader::new(colors_v, &path, warnings);
        let colors = GlowColors {
            primary: c.color("primary", d.colors.primary),
            secondary: c.color("secondary", d.colors.secondary),
            ambient: c.color("ambient", d.colors.ambient),
            dots: c.color("dots", d.colors.dots),
            dots_on_light: c.color("dots_on_light", d.colors.dots_on_light),
            highlight: c.color("highlight", d.colors.highlight),
        };
        let path = format!("{CONFIG_KEY}.glow");
        let mut g = Reader::new(glow_v, &path, warnings);
        let glow = HaloConfig {
            enabled: g.bool("enabled", d.glow.enabled),
            intensity: g.number("intensity", INTENSITY, d.glow.intensity.into()) as f32,
            blur_radius: g.number("blur_radius", BLUR_RADIUS, d.glow.blur_radius.into()) as f32,
            spread: g.number("spread", SPREAD, d.glow.spread.into()) as f32,
        };
        let path = format!("{CONFIG_KEY}.dot_matrix");
        let mut m = Reader::new(dots_v, &path, warnings);
        let mut dot_matrix = DotConfig {
            enabled: m.bool("enabled", d.dot_matrix.enabled),
            size: m.number("size", DOT_SIZE, d.dot_matrix.size.into()) as f32,
            spacing: m.number("spacing", DOT_SPACING, d.dot_matrix.spacing.into()) as f32,
            opacity: m.number("opacity", OPACITY, d.dot_matrix.opacity.into()) as f32,
            opacity_on_light: m.number(
                "opacity_on_light",
                OPACITY,
                d.dot_matrix.opacity_on_light.into(),
            ) as f32,
            adaptive_contrast: m.bool("adaptive_contrast", d.dot_matrix.adaptive_contrast),
            light_threshold: m.number(
                "light_threshold",
                LIGHT_THRESHOLD,
                d.dot_matrix.light_threshold.into(),
            ) as f32,
        };
        // Dots that touch are a fill, not a matrix.
        if dot_matrix.spacing < dot_matrix.size * 1.5 {
            warnings.push(format!(
                "{CONFIG_KEY}.dot_matrix.spacing {} is under 1.5 × size {}; using the default size and spacing",
                dot_matrix.spacing, dot_matrix.size
            ));
            dot_matrix.size = d.dot_matrix.size;
            dot_matrix.spacing = d.dot_matrix.spacing;
        }
        let path = format!("{CONFIG_KEY}.animation");
        let mut a = Reader::new(anim_v, &path, warnings);
        let ms = |r: &mut Reader, key: &str, range, default: u32| {
            r.number(key, range, default.into()).round() as u32
        };
        let animation = AnimationConfig {
            flow_duration_ms: ms(
                &mut a,
                "flow_duration_ms",
                FLOW_MS,
                d.animation.flow_duration_ms,
            ),
            breathing_duration_ms: ms(
                &mut a,
                "breathing_duration_ms",
                BREATHING_MS,
                d.animation.breathing_duration_ms,
            ),
            fade_in_ms: ms(&mut a, "fade_in_ms", FADE_MS, d.animation.fade_in_ms),
            fade_out_ms: ms(&mut a, "fade_out_ms", FADE_MS, d.animation.fade_out_ms),
            organic_motion: a.bool("organic_motion", d.animation.organic_motion),
        };
        GlowConfig {
            enabled,
            colors,
            glow,
            dot_matrix,
            animation,
            respect_reduced_motion,
        }
    }

    /// The whole object, every key present (what `desktop.json` and `ui.glow` show).
    pub fn to_json(&self) -> Value {
        // f32 → shortest decimal that reads back the same (0.75, not 0.75000001).
        // Whole numbers stay integers (100, not 100.0), as the person writes them.
        let n = |v: f32| -> Value {
            let text = format!("{v}");
            match text.parse::<i64>() {
                Ok(i) => Value::from(i),
                Err(_) => text.parse::<f64>().map(Value::from).unwrap_or(Value::Null),
            }
        };
        json!({
            "enabled": self.enabled,
            "colors": {
                "primary": hex(self.colors.primary),
                "secondary": hex(self.colors.secondary),
                "ambient": hex(self.colors.ambient),
                "dots": hex(self.colors.dots),
                "dots_on_light": hex(self.colors.dots_on_light),
                "highlight": hex(self.colors.highlight),
            },
            "glow": {
                "enabled": self.glow.enabled,
                "intensity": n(self.glow.intensity),
                "blur_radius": n(self.glow.blur_radius),
                "spread": n(self.glow.spread),
            },
            "dot_matrix": {
                "enabled": self.dot_matrix.enabled,
                "size": n(self.dot_matrix.size),
                "spacing": n(self.dot_matrix.spacing),
                "opacity": n(self.dot_matrix.opacity),
                "opacity_on_light": n(self.dot_matrix.opacity_on_light),
                "adaptive_contrast": self.dot_matrix.adaptive_contrast,
                "light_threshold": n(self.dot_matrix.light_threshold),
            },
            "animation": {
                "flow_duration_ms": self.animation.flow_duration_ms,
                "breathing_duration_ms": self.animation.breathing_duration_ms,
                "fade_in_ms": self.animation.fade_in_ms,
                "fade_out_ms": self.animation.fade_out_ms,
                "organic_motion": self.animation.organic_motion,
            },
            "respect_reduced_motion": self.respect_reduced_motion,
        })
    }

    /// Applies a partial object (same shape as the file) over this one. Bad values keep
    /// the default of that field and are reported, like the file.
    pub fn patched(&self, patch: &Value, warnings: &mut Vec<String>) -> GlowConfig {
        let mut merged = self.to_json();
        merge(&mut merged, patch);
        GlowConfig::parse(&merged, warnings)
    }
}

fn merge(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                match base.get_mut(key) {
                    Some(slot) if slot.is_object() && value.is_object() => merge(slot, value),
                    _ => {
                        base.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (base, patch) => *base = patch.clone(),
    }
}

/// Who changed the space last (spec 042-B registry), as the glow needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorFact {
    /// An agent or another client, not the person at the window nor a group's own sync.
    pub agent: bool,
    pub at_ms: u64,
}

/// What the window knows about one space this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpaceSignal {
    pub actor: Option<ActorFact>,
    /// A mutation of a tagged client is running on the space right now.
    pub in_flight: bool,
    /// The actor's connection is paused or revoked.
    pub stopped: bool,
    /// The person holds the manual control of the space.
    pub manual: bool,
    /// Spec 053: the person took control in a handoff (the agent waits for them).
    pub handoff_taken: bool,
}

/// A provenance label that is an agent: everything but the window's person and a review
/// group's own synchronization (an untagged CLI or stdin controller is a client too).
pub fn is_agent_label(client: &str) -> bool {
    client != nautaz_protocol::LABEL_USER && client != nautaz_protocol::LABEL_GROUP
}

/// Whether an agent controls the space now: a mutation of it is running, or an agent
/// changed it within [`AGENT_HOLD_MS`]. The person takes it back with the manual control,
/// by acting on the space from the window (the actor becomes `user`), or by pausing or
/// revoking the connection.
pub fn agent_in_control(signal: &SpaceSignal, now_ms: u64) -> bool {
    if signal.manual || signal.stopped || signal.handoff_taken {
        return false;
    }
    if signal.in_flight {
        return true;
    }
    signal
        .actor
        .is_some_and(|a| a.agent && now_ms.saturating_sub(a.at_ms) < AGENT_HOLD_MS)
}

/// Enter/exit envelope of one panel: linear progress, eased output.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Fade {
    pub progress: f32,
}

impl Fade {
    /// Moves toward `on` by `dt_ms`. A zero duration jumps.
    pub fn step(&mut self, on: bool, dt_ms: f32, fade_in_ms: u32, fade_out_ms: u32) {
        let (target, duration) = if on {
            (1.0, fade_in_ms)
        } else {
            (0.0, fade_out_ms)
        };
        if duration == 0 {
            self.progress = target;
            return;
        }
        let delta = dt_ms.max(0.0) / duration as f32;
        self.progress = if on {
            (self.progress + delta).min(1.0)
        } else {
            (self.progress - delta).max(0.0)
        };
    }

    /// Smoothstep of the progress (soft start and end).
    pub fn level(&self) -> f32 {
        smoothstep(self.progress)
    }

    pub fn idle(&self) -> bool {
        self.progress <= 0.0
    }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// How the halo moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// Waves and noise flowing in both directions, irregular breathing.
    Organic,
    /// One wave at constant speed, regular sine breathing.
    Linear,
    /// Reduced motion: no movement, a still halo (only the fades remain).
    Still,
}

impl Motion {
    pub fn as_str(self) -> &'static str {
        match self {
            Motion::Organic => "organic",
            Motion::Linear => "linear",
            Motion::Still => "still",
        }
    }
}

/// The motion for a config and the system's reduced-motion setting.
pub fn motion(config: &GlowConfig, reduced_motion: bool) -> Motion {
    if reduced_motion && config.respect_reduced_motion {
        Motion::Still
    } else if config.animation.organic_motion {
        Motion::Organic
    } else {
        Motion::Linear
    }
}

/// The halo at one instant: how far it reaches inward (0–1 of `spread`) and how bright it
/// is (0–1) at [`POINTS`] evenly spaced points of the perimeter (clockwise from the top
/// left corner), and the breathing (0–1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlowFrame {
    pub reach: [f32; POINTS],
    pub bright: [f32; POINTS],
    pub breath: f32,
}

/// A bump centered at `center` on the closed perimeter `[0, 1)`.
fn bump(s: f64, center: f64, width: f64) -> f64 {
    let d = (s - center).rem_euclid(1.0);
    let d = d.min(1.0 - d);
    (-(d / width).powi(2)).exp()
}

/// The halo at `t_ms` (deterministic; the same time gives the same frame).
pub fn glow_frame(config: &GlowConfig, t_ms: f64, motion: Motion) -> GlowFrame {
    let flow = config.animation.flow_duration_ms.max(1) as f64;
    let breathing = config.animation.breathing_duration_ms.max(1) as f64;
    let mut reach = [0.0f32; POINTS];
    let mut bright = [0.0f32; POINTS];
    let breath = match motion {
        Motion::Still => 1.0,
        Motion::Linear => 0.5 - 0.5 * (TAU * t_ms / breathing).cos(),
        Motion::Organic => {
            // A main cycle with a slower, incommensurate swell: never quite the same twice.
            let main = 0.5 - 0.5 * (TAU * t_ms / breathing).cos();
            let swell = 0.5 - 0.5 * (TAU * t_ms / (breathing * 2.618) + 1.3).cos();
            (0.75 * main + 0.25 * swell).clamp(0.0, 1.0)
        }
    };
    let phase = t_ms / flow;
    for i in 0..POINTS {
        let s = i as f64 / POINTS as f64;
        let (r, b) = match motion {
            Motion::Still => (0.7, 0.75),
            Motion::Linear => {
                let wave = bump(s, phase, 0.16);
                (0.45 + 0.55 * wave, 0.55 + 0.45 * wave)
            }
            Motion::Organic => {
                // Two waves travel the perimeter in opposite directions at unrelated speeds;
                // low-frequency noise (whole periods around the perimeter, so it closes)
                // drifts on top. Breathing pushes the halo inward and brightens it.
                let a = bump(s, phase, 0.14);
                let b = bump(s, -phase * 0.618 + 0.37, 0.2);
                let noise = 0.5
                    + 0.25 * (TAU * (s * 2.0 + t_ms / (flow * 1.7)) + 0.4).sin()
                    + 0.15 * (TAU * (s * 3.0 - t_ms / (flow * 2.3)) + 2.1).sin()
                    + 0.1 * (TAU * (s * 5.0 + t_ms / (flow * 0.9)) + 4.2).sin();
                let waves = (a + 0.7 * b).min(1.0);
                // Crests stand out as luminous hotspots; troughs stay a dim glow.
                (
                    0.3 + 0.4 * waves + 0.3 * noise * (0.6 + 0.4 * breath),
                    0.25 + 0.6 * waves + 0.15 * noise,
                )
            }
        };
        reach[i] = r.clamp(0.1, 1.0) as f32;
        bright[i] = b.clamp(0.0, 1.0) as f32;
    }
    GlowFrame {
        reach,
        bright,
        breath: breath as f32,
    }
}

/// Floats of one panel's uniform block, in the shader's `Glow` struct order.
pub const UNIFORM_FLOATS: usize = 4 * (1 + 5 + 3 + 2 * POINTS / 4);

/// Normalized sRGB (gamma) components of a color, alpha 1.
fn rgba(color: Rgb) -> [f32; 4] {
    [
        color.r as f32 / 255.0,
        color.g as f32 / 255.0,
        color.b as f32 / 255.0,
        1.0,
    ]
}

/// The uniform block of one panel: `rect` (physical px: x, y, w, h), the five colors from
/// the config, the halo (alpha, spread px, blur px, on), the dots (radius px, spacing px,
/// alpha, on), misc (linear framebuffer, dot glint, 0, 0) and the two curves. `level` is
/// the fade envelope; `ppp` converts the config's logical px to physical px. Over a light
/// page (`page_light`, with `adaptive_contrast`) the dots take `dots_on_light` at
/// `opacity_on_light`, the crests take `primary` (Bruma and Sal vanish on white) and the
/// dots keep their own color under the halo (glint 0) instead of brightening toward the
/// highlight, which over the light rim would wash them out.
#[allow(clippy::too_many_arguments)]
pub fn uniform(
    config: &GlowConfig,
    frame: &GlowFrame,
    level: f32,
    rect: [f32; 4],
    ppp: f32,
    linear_framebuffer: bool,
    page_light: bool,
) -> [f32; UNIFORM_FLOATS] {
    let mut out = [0.0f32; UNIFORM_FLOATS];
    let mut at = 0;
    let mut put = |values: [f32; 4]| {
        out[at..at + 4].copy_from_slice(&values);
        at += 4;
    };
    put(rect);
    let c = config.colors;
    let light = page_light && config.dot_matrix.adaptive_contrast;
    let (dots, highlight, dot_opacity, glint) = if light {
        (
            c.dots_on_light,
            c.primary,
            config.dot_matrix.opacity_on_light,
            0.0,
        )
    } else {
        (c.dots, c.highlight, config.dot_matrix.opacity, 1.0)
    };
    for color in [c.primary, c.secondary, c.ambient, dots, highlight] {
        put(rgba(color));
    }
    let breath = 0.7 + 0.3 * frame.breath;
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    put([
        config.glow.intensity * level * breath,
        config.glow.spread * ppp * (0.85 + 0.15 * frame.breath),
        config.glow.blur_radius * ppp,
        on(config.glow.enabled),
    ]);
    put([
        config.dot_matrix.size * ppp / 2.0,
        config.dot_matrix.spacing * ppp,
        dot_opacity * level,
        on(config.dot_matrix.enabled),
    ]);
    put([on(linear_framebuffer), glint, 0.0, 0.0]);
    for chunk in frame.reach.chunks(4).chain(frame.bright.chunks(4)) {
        put([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    out
}

/// Average perceptual luma (Rec. 709 weights on the gamma-encoded channels, 0–1) of a
/// BGRA frame, from a sparse grid of at most 48×32 samples: cheap enough to run a few
/// times per second on the UI thread. `None` without a usable frame.
pub fn page_luma(width: u32, height: u32, bgra: &[u8]) -> Option<f32> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || bgra.len() < w * h * 4 {
        return None;
    }
    let (cols, rows) = (w.min(48), h.min(32));
    let mut sum = 0.0f32;
    for row in 0..rows {
        let y = (row * h + h / 2) / rows;
        for col in 0..cols {
            let x = (col * w + w / 2) / cols;
            let at = (y * w + x) * 4;
            let (b, g, r) = (bgra[at], bgra[at + 1], bgra[at + 2]);
            sum += (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)) / 255.0;
        }
    }
    Some(sum / (cols * rows) as f32)
}

/// Whether a page counts as light: above `threshold` + the hysteresis band, or inside the
/// band and already light (a page near the threshold does not flicker between colors).
pub fn page_is_light(luma: f32, threshold: f32, was_light: bool) -> bool {
    if was_light {
        luma >= threshold - LIGHT_HYSTERESIS
    } else {
        luma > threshold + LIGHT_HYSTERESIS
    }
}

/// Whether the config draws anything at all (both components off = no work).
pub fn draws_anything(config: &GlowConfig) -> bool {
    config.enabled
        && ((config.glow.enabled && config.glow.intensity > 0.0)
            || (config.dot_matrix.enabled
                && (config.dot_matrix.opacity > 0.0
                    || (config.dot_matrix.adaptive_contrast
                        && config.dot_matrix.opacity_on_light > 0.0))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> Value {
        json!({
            "enabled": true,
            "colors": { "primary": "#236F7A", "secondary": "#91CFD7", "ambient": "#103E48", "dots": "#E7EEF0", "dots_on_light": "#236F7A", "highlight": "#F6F8F7" },
            "glow": { "enabled": true, "intensity": 1, "blur_radius": 48, "spread": 160 },
            "dot_matrix": { "enabled": true, "size": 1.4, "spacing": 6, "opacity": 0.4, "opacity_on_light": 0.4, "adaptive_contrast": true, "light_threshold": 0.6 },
            "animation": { "flow_duration_ms": 6000, "breathing_duration_ms": 3000, "fade_in_ms": 500, "fade_out_ms": 700, "organic_motion": true },
            "respect_reduced_motion": true
        })
    }

    #[test]
    fn s054_defaults_are_the_documented_schema_and_the_brand_tokens() {
        let mut warnings = Vec::new();
        let parsed = GlowConfig::parse(&schema(), &mut warnings);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(parsed, GlowConfig::default());
        assert_eq!(GlowConfig::default().to_json(), schema());
        assert_eq!(GlowConfig::default().colors.primary, AGENT_GLOW.primary);
        assert_eq!(GlowConfig::default().colors.highlight, AGENT_GLOW.highlight);
        assert_eq!(
            GlowConfig::default().colors.dots_on_light,
            AGENT_GLOW.dots_on_light
        );
    }

    #[test]
    fn s054_every_key_round_trips() {
        let custom = json!({
            "enabled": false,
            "colors": { "primary": "#112233", "secondary": "#445566", "ambient": "#778899", "dots": "#AABBCC", "dots_on_light": "#223344", "highlight": "#DDEEFF" },
            "glow": { "enabled": false, "intensity": 0.5, "blur_radius": 12, "spread": 240 },
            "dot_matrix": { "enabled": false, "size": 2, "spacing": 10, "opacity": 0.2, "opacity_on_light": 0.7, "adaptive_contrast": false, "light_threshold": 0.45 },
            "animation": { "flow_duration_ms": 9000, "breathing_duration_ms": 4000, "fade_in_ms": 0, "fade_out_ms": 1200, "organic_motion": false },
            "respect_reduced_motion": false
        });
        let mut warnings = Vec::new();
        let parsed = GlowConfig::parse(&custom, &mut warnings);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(parsed.to_json(), custom);
        assert!(!parsed.enabled && !parsed.glow.enabled && !parsed.dot_matrix.enabled);
        assert_eq!(parsed.colors.ambient, Rgb::new(0x77, 0x88, 0x99));
    }

    #[test]
    fn s054_bad_values_fall_back_one_by_one_with_a_warning() {
        let bad = json!({
            "enabled": "yes",
            "colors": { "primary": "teal", "dots": "#abc" },
            "glow": { "intensity": 1.5, "blur_radius": -1, "spread": "far" },
            "dot_matrix": { "opacity": 0.5 },
            "animation": { "fade_in_ms": 99999, "organic_motion": false },
            "mystery": 1
        });
        let mut warnings = Vec::new();
        let parsed = GlowConfig::parse(&bad, &mut warnings);
        let d = GlowConfig::default();
        assert_eq!(parsed.enabled, d.enabled);
        assert_eq!(parsed.colors.primary, d.colors.primary);
        // #RGB is accepted (same rule as the report brands).
        assert_eq!(parsed.colors.dots, Rgb::new(0xAA, 0xBB, 0xCC));
        assert_eq!(parsed.glow.intensity, d.glow.intensity);
        assert_eq!(parsed.glow.blur_radius, d.glow.blur_radius);
        assert_eq!(parsed.glow.spread, d.glow.spread);
        assert_eq!(parsed.dot_matrix.opacity, 0.5);
        assert_eq!(parsed.animation.fade_in_ms, d.animation.fade_in_ms);
        assert!(!parsed.animation.organic_motion);
        let text = warnings.join("\n");
        for needle in [
            "agent_activity_glow.enabled",
            "colors.primary",
            "glow.intensity",
            "glow.blur_radius",
            "glow.spread",
            "animation.fade_in_ms",
            "mystery",
        ] {
            assert!(text.contains(needle), "{needle} not in {text}");
        }
        assert_eq!(warnings.len(), 7, "{warnings:?}");
    }

    #[test]
    fn s054_non_object_sections_and_touching_dots_reset() {
        let mut warnings = Vec::new();
        let parsed = GlowConfig::parse(&json!({"glow": 3}), &mut warnings);
        assert_eq!(parsed.glow, GlowConfig::default().glow);
        assert_eq!(warnings.len(), 1);
        let mut warnings = Vec::new();
        let parsed = GlowConfig::parse(
            &json!({"dot_matrix": {"size": 6, "spacing": 7}}),
            &mut warnings,
        );
        assert_eq!(
            parsed.dot_matrix.size,
            GlowConfig::default().dot_matrix.size
        );
        assert_eq!(parsed.dot_matrix.spacing, 6.0);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let mut warnings = Vec::new();
        GlowConfig::parse(&json!(null), &mut warnings);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn s054_patch_changes_only_what_it_names() {
        let mut warnings = Vec::new();
        let base = GlowConfig::default();
        let next = base.patched(
            &json!({"glow": {"intensity": 0.4}, "colors": {"dots": "#FFFFFF"}}),
            &mut warnings,
        );
        assert!(warnings.is_empty());
        assert_eq!(next.glow.intensity, 0.4);
        assert_eq!(next.glow.spread, base.glow.spread);
        assert_eq!(next.colors.dots, Rgb::new(255, 255, 255));
        assert_eq!(next.colors.primary, base.colors.primary);
        let bad = next.patched(&json!({"glow": {"intensity": 7}}), &mut warnings);
        assert_eq!(bad.glow.intensity, base.glow.intensity);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn s054_agents_control_until_they_let_go_or_the_person_takes_over() {
        let agent = |at_ms| SpaceSignal {
            actor: Some(ActorFact { agent: true, at_ms }),
            ..Default::default()
        };
        assert!(!agent_in_control(&SpaceSignal::default(), 10_000));
        assert!(agent_in_control(&agent(10_000), 10_000));
        assert!(agent_in_control(&agent(10_000), 10_000 + AGENT_HOLD_MS - 1));
        assert!(!agent_in_control(&agent(10_000), 10_000 + AGENT_HOLD_MS));
        // A running mutation keeps it on whatever the age.
        let running = SpaceSignal {
            in_flight: true,
            ..agent(0)
        };
        assert!(agent_in_control(&running, 10 * AGENT_HOLD_MS));
        // The person acted last, or took the manual control, or paused the client.
        let user = SpaceSignal {
            actor: Some(ActorFact {
                agent: false,
                at_ms: 10_000,
            }),
            ..Default::default()
        };
        assert!(!agent_in_control(&user, 10_000));
        let manual = SpaceSignal {
            manual: true,
            in_flight: true,
            ..agent(10_000)
        };
        assert!(!agent_in_control(&manual, 10_000));
        let paused = SpaceSignal {
            stopped: true,
            ..agent(10_000)
        };
        assert!(!agent_in_control(&paused, 10_000));
        // Spec 053: while the person holds a handoff, even an agent's wait is not control.
        let handoff = SpaceSignal {
            handoff_taken: true,
            in_flight: true,
            ..agent(10_000)
        };
        assert!(!agent_in_control(&handoff, 10_000));
        // Clock skew (actor in the future) still counts as recent.
        assert!(agent_in_control(&agent(20_000), 10_000));
    }

    #[test]
    fn s054_labels_user_and_group_are_not_agents() {
        assert!(!is_agent_label("user"));
        assert!(!is_agent_label("group"));
        for label in ["claude-code", "codex-mcp-client", "local"] {
            assert!(is_agent_label(label), "{label}");
        }
    }

    #[test]
    fn s054_fade_enters_and_leaves_smoothly_in_the_configured_time() {
        let mut fade = Fade::default();
        assert!(fade.idle());
        fade.step(true, 250.0, 500, 700);
        assert!((fade.progress - 0.5).abs() < 1e-6);
        assert!((fade.level() - 0.5).abs() < 1e-6);
        fade.step(true, 100.0, 500, 700);
        let early = fade.level();
        fade.step(true, 1000.0, 500, 700);
        assert_eq!(fade.level(), 1.0);
        assert!(early > 0.5 && early < 1.0);
        fade.step(false, 350.0, 500, 700);
        assert!((fade.progress - 0.5).abs() < 1e-6);
        fade.step(false, 350.0, 500, 700);
        assert!(fade.idle());
        // Eased: slow at both ends.
        let mut a = Fade { progress: 0.05 };
        assert!(a.level() < 0.05);
        a.progress = 0.95;
        assert!(a.level() > 0.95);
        // Zero duration jumps; negative time does nothing.
        let mut b = Fade::default();
        b.step(true, 0.0, 0, 0);
        assert_eq!(b.progress, 1.0);
        b.step(false, -5.0, 0, 10);
        assert_eq!(b.progress, 1.0);
    }

    #[test]
    fn s054_reduced_motion_is_still_and_respects_the_switch() {
        let mut config = GlowConfig::default();
        assert_eq!(motion(&config, false), Motion::Organic);
        assert_eq!(motion(&config, true), Motion::Still);
        config.animation.organic_motion = false;
        assert_eq!(motion(&config, false), Motion::Linear);
        config.respect_reduced_motion = false;
        assert_eq!(motion(&config, true), Motion::Linear);
        let a = glow_frame(&config, 0.0, Motion::Still);
        let b = glow_frame(&config, 12_345.0, Motion::Still);
        assert_eq!(a, b);
        assert!(a.reach.iter().all(|r| *r == a.reach[0]));
    }

    #[test]
    fn s054_frames_are_deterministic_bounded_and_moving() {
        let config = GlowConfig::default();
        for motion in [Motion::Organic, Motion::Linear] {
            let a = glow_frame(&config, 1234.0, motion);
            assert_eq!(a, glow_frame(&config, 1234.0, motion));
            let b = glow_frame(&config, 1834.0, motion);
            assert_ne!(a.reach, b.reach, "{motion:?} moves");
            for frame in [a, b] {
                assert!(frame.reach.iter().all(|r| (0.1..=1.0).contains(r)));
                assert!(frame.bright.iter().all(|r| (0.0..=1.0).contains(r)));
                assert!((0.0..=1.0).contains(&frame.breath));
            }
        }
    }

    #[test]
    fn s054_flow_travels_around_the_perimeter_in_one_flow_duration() {
        let config = GlowConfig::default();
        let flow = config.animation.flow_duration_ms as f64;
        let peak = |t: f64| {
            let f = glow_frame(&config, t, Motion::Linear);
            (0..POINTS)
                .max_by(|a, b| f.reach[*a].total_cmp(&f.reach[*b]))
                .unwrap()
        };
        assert_eq!(peak(0.0), 0);
        assert_eq!(peak(flow / 4.0), POINTS / 4);
        assert_eq!(peak(flow / 2.0), POINTS / 2);
        assert_eq!(peak(flow), 0);
        // Organic flow is periodic around the corner too (no seam at s = 0 / 1).
        let f = glow_frame(&config, 777.0, Motion::Organic);
        let seam = (f.reach[0] - f.reach[POINTS - 1]).abs();
        let step = (f.reach[1] - f.reach[0]).abs();
        assert!(seam < 0.2 && step < 0.2, "{seam} {step}");
    }

    #[test]
    fn s054_breathing_follows_its_duration() {
        let config = GlowConfig::default();
        let period = config.animation.breathing_duration_ms as f64;
        let linear = |t| glow_frame(&config, t, Motion::Linear).breath;
        assert!(linear(0.0) < 1e-6);
        assert!((linear(period / 2.0) - 1.0).abs() < 1e-6);
        assert!(linear(period) < 1e-6);
        // Organic breathing is irregular: two cycles never match exactly.
        let organic = |t| glow_frame(&config, t, Motion::Organic).breath;
        assert!((organic(period / 2.0) - organic(period * 1.5)).abs() > 1e-3);
    }

    #[test]
    fn s054_uniform_carries_config_colors_and_scales_with_ppp_and_level() {
        let mut config = GlowConfig::default();
        config.colors.primary = Rgb::new(255, 0, 0);
        let frame = glow_frame(&config, 0.0, Motion::Still);
        let u = uniform(
            &config,
            &frame,
            1.0,
            [10.0, 20.0, 300.0, 200.0],
            2.0,
            false,
            false,
        );
        assert_eq!(u.len(), UNIFORM_FLOATS);
        assert_eq!(&u[0..4], &[10.0, 20.0, 300.0, 200.0]);
        assert_eq!(&u[4..8], &[1.0, 0.0, 0.0, 1.0]);
        let ambient = rgba(config.colors.ambient);
        assert_eq!(&u[12..16], &ambient);
        // Halo: still breath = 1 → alpha = intensity, spread × ppp, blur × ppp.
        assert!((u[24] - config.glow.intensity).abs() < 1e-6);
        assert!((u[25] - config.glow.spread * 2.0).abs() < 1e-4);
        assert_eq!(u[26], config.glow.blur_radius * 2.0);
        assert_eq!(u[27], 1.0);
        // Dots: radius, spacing, opacity.
        assert!((u[28] - config.dot_matrix.size).abs() < 1e-6);
        assert_eq!(u[29], 12.0);
        assert!((u[30] - config.dot_matrix.opacity).abs() < 1e-6);
        assert_eq!(u[32], 0.0);
        assert_eq!(u[36], frame.reach[0]);
        assert_eq!(u[36 + POINTS], frame.bright[0]);
        // The envelope scales both alphas; a switched-off component says so.
        config.glow.enabled = false;
        let half = uniform(&config, &frame, 0.5, [0.0; 4], 1.0, true, false);
        assert!((half[24] - config.glow.intensity * 0.5).abs() < 1e-6);
        assert!((half[30] - config.dot_matrix.opacity * 0.5).abs() < 1e-6);
        assert_eq!(half[27], 0.0);
        assert_eq!(half[32], 1.0);
    }

    #[test]
    fn s054_nothing_to_draw_means_no_work() {
        let mut config = GlowConfig::default();
        assert!(draws_anything(&config));
        config.glow.enabled = false;
        assert!(draws_anything(&config));
        config.dot_matrix.opacity = 0.0;
        // Light pages still get dots at their own opacity.
        assert!(draws_anything(&config));
        config.dot_matrix.opacity_on_light = 0.0;
        assert!(!draws_anything(&config));
        config.dot_matrix.opacity_on_light = 0.5;
        config.dot_matrix.adaptive_contrast = false;
        assert!(!draws_anything(&config));
        let off = GlowConfig {
            enabled: false,
            ..GlowConfig::default()
        };
        assert!(!draws_anything(&off));
    }

    /// A `w`×`h` BGRA frame of one opaque color.
    fn solid(w: u32, h: u32, (r, g, b): (u8, u8, u8)) -> Vec<u8> {
        [b, g, r, 255].repeat((w * h) as usize)
    }

    #[test]
    fn s054_page_luma_reads_the_frame() {
        let white = page_luma(320, 200, &solid(320, 200, (255, 255, 255))).unwrap();
        assert!(white > 0.99, "{white}");
        let dark = page_luma(320, 200, &solid(320, 200, (0x0F, 0x2A, 0x30))).unwrap();
        assert!(dark < 0.2, "{dark}");
        // Half white, half black: the average, not the first pixel.
        let mut half = solid(100, 100, (0, 0, 0));
        for row in 0..100 {
            for col in 50..100 {
                let at = (row * 100 + col) * 4;
                half[at..at + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let mixed = page_luma(100, 100, &half).unwrap();
        assert!((mixed - 0.5).abs() < 0.08, "{mixed}");
        // No frame yet, or a frame shorter than its size says: no estimate.
        assert_eq!(page_luma(0, 0, &[]), None);
        assert_eq!(page_luma(10, 10, &[0; 12]), None);
    }

    #[test]
    fn s054_light_page_decision_has_hysteresis() {
        let t = 0.6;
        assert!(page_is_light(0.95, t, false));
        assert!(!page_is_light(0.2, t, true));
        // Near the threshold the previous answer holds (no flicker on a mixed page).
        assert!(page_is_light(0.58, t, true));
        assert!(!page_is_light(0.62, t, false));
        assert!(page_is_light(0.66, t, false));
        assert!(!page_is_light(0.54, t, true));
    }

    #[test]
    fn s054_light_pages_swap_the_dots_and_the_highlight() {
        let config = GlowConfig::default();
        let frame = glow_frame(&config, 0.0, Motion::Still);
        let dark = uniform(&config, &frame, 1.0, [0.0; 4], 1.0, false, false);
        let light = uniform(&config, &frame, 1.0, [0.0; 4], 1.0, false, true);
        // Slots: rect, primary, secondary, ambient, dots, highlight.
        assert_eq!(dark[16..20], rgba(config.colors.dots));
        assert_eq!(light[16..20], rgba(config.colors.dots_on_light));
        assert_eq!(dark[20..24], rgba(config.colors.highlight));
        assert_eq!(light[20..24], rgba(config.colors.primary));
        // The halo body and rim keep their colors.
        assert_eq!(dark[4..16], light[4..16]);
        // Dots: their own opacity on each kind of page, and on a light page they keep
        // their color under the halo (glint 0) instead of turning toward the highlight.
        assert_eq!(dark[33], 1.0);
        assert_eq!(light[33], 0.0);
        let mut tuned = config;
        tuned.dot_matrix.opacity = 0.3;
        tuned.dot_matrix.opacity_on_light = 0.8;
        let dark = uniform(&tuned, &frame, 1.0, [0.0; 4], 1.0, false, false);
        let light = uniform(&tuned, &frame, 1.0, [0.0; 4], 1.0, false, true);
        assert!((dark[30] - 0.3).abs() < 1e-6);
        assert!((light[30] - 0.8).abs() < 1e-6);
        // The fade envelope scales the light-page opacity too.
        let half = uniform(&tuned, &frame, 0.5, [0.0; 4], 1.0, false, true);
        assert!((half[30] - 0.4).abs() < 1e-6);
        // Adaptive contrast off: a light page changes nothing.
        let mut fixed = config;
        fixed.dot_matrix.adaptive_contrast = false;
        assert_eq!(
            uniform(&fixed, &frame, 1.0, [0.0; 4], 1.0, false, true),
            uniform(&fixed, &frame, 1.0, [0.0; 4], 1.0, false, false)
        );
    }

    #[test]
    fn s054_bad_threshold_falls_back() {
        let mut warnings = Vec::new();
        let parsed = GlowConfig::parse(
            &json!({"dot_matrix": {"light_threshold": 1.5, "adaptive_contrast": "yes", "opacity_on_light": 1.2}, "colors": {"dots_on_light": "dark"}}),
            &mut warnings,
        );
        assert_eq!(parsed.dot_matrix, GlowConfig::default().dot_matrix);
        assert_eq!(parsed.colors.dots_on_light, AGENT_GLOW.dots_on_light);
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("dot_matrix.opacity_on_light"))
        );
        let mut warnings = Vec::new();
        let parsed = GlowConfig::parse(
            &json!({"dot_matrix": {"opacity_on_light": -0.1}}),
            &mut warnings,
        );
        assert_eq!(parsed.dot_matrix.opacity_on_light, 0.4);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }
}
