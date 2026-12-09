//! Spec 015: pure math of the Canopy tools — element measurement, color formats and WCAG
//! contrast, media-query breakpoints, page palette and technology detection.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Axis-aligned rectangle in CSS pixels (document coordinates unless stated).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct CanopyRect {
    pub x: f64,
    pub y: f64,
    #[serde(alias = "w")]
    pub width: f64,
    #[serde(alias = "h")]
    pub height: f64,
}

/// Distances between two rectangles (`from` = a, `to` = b) and the labelled segments to
/// draw them.
pub fn measure_rects(a: CanopyRect, b: CanopyRect) -> Value {
    let (al, ar, at, ab) = edges(a);
    let (bl, br, bt, bb) = edges(b);
    let horizontal = axis_gap(al, ar, bl, br);
    let vertical = axis_gap(at, ab, bt, bb);
    let overlap_w = (ar.min(br) - al.max(bl)).max(0.0);
    let overlap_h = (ab.min(bb) - at.max(bt)).max(0.0);
    let contains = al <= bl && ar >= br && at <= bt && ab >= bb;
    let inside = bl <= al && br >= ar && bt <= at && bb >= ab;
    let (acx, acy) = (a.x + a.width / 2.0, a.y + a.height / 2.0);
    let (bcx, bcy) = (b.x + b.width / 2.0, b.y + b.height / 2.0);
    let relation = if contains && a != b {
        "contains"
    } else if inside {
        if a == b { "same" } else { "inside" }
    } else if horizontal < 0.0 && vertical < 0.0 {
        "overlapping"
    } else if horizontal >= 0.0 && vertical < 0.0 {
        if bl >= ar { "left-of" } else { "right-of" }
    } else if vertical >= 0.0 && horizontal < 0.0 {
        if bt >= ab { "above" } else { "below" }
    } else {
        "diagonal"
    };
    let mut segments = Vec::new();
    let mut segment = |x1: f64, y1: f64, x2: f64, y2: f64| {
        let length = (x2 - x1).hypot(y2 - y1);
        if length > 0.0 {
            segments.push(json!({
                "x1": r2(x1), "y1": r2(y1), "x2": r2(x2), "y2": r2(y2),
                "label": canopy_distance_label(length),
            }));
        }
    };
    let (left_edge, right_edge) = if bl >= ar { (ar, bl) } else { (br, al) };
    let (top_edge, bottom_edge) = if bt >= ab { (ab, bt) } else { (bb, at) };
    let mut insets = Value::Null;
    match relation {
        "left-of" | "right-of" => {
            let y = (at.max(bt) + ab.min(bb)) / 2.0;
            segment(left_edge, y, right_edge, y);
        }
        "above" | "below" => {
            let x = (al.max(bl) + ar.min(br)) / 2.0;
            segment(x, top_edge, x, bottom_edge);
        }
        "diagonal" => {
            segment(left_edge, acy, right_edge, acy);
            segment(bcx, top_edge, bcx, bottom_edge);
        }
        "contains" | "inside" => {
            let (outer, inner) = if relation == "contains" {
                (a, b)
            } else {
                (b, a)
            };
            let (ol, or, ot, ob) = edges(outer);
            let (il, ir, it, ib) = edges(inner);
            let (icx, icy) = (inner.x + inner.width / 2.0, inner.y + inner.height / 2.0);
            insets = json!({
                "top": r2(it - ot), "right": r2(or - ir), "bottom": r2(ob - ib), "left": r2(il - ol),
            });
            segment(icx, ot, icx, it);
            segment(ir, icy, or, icy);
            segment(icx, ib, icx, ob);
            segment(ol, icy, il, icy);
        }
        _ => {}
    }
    let mut value = json!({
        "from": rect_json(a),
        "to": rect_json(b),
        "relation": relation,
        "gap": {"horizontal": r2(horizontal), "vertical": r2(vertical)},
        "edges": {"left": r2(bl - al), "right": r2(br - ar), "top": r2(bt - at), "bottom": r2(bb - ab)},
        "centers": {"dx": r2(bcx - acx), "dy": r2(bcy - acy), "distance": r2((bcx - acx).hypot(bcy - acy))},
        "overlap": {
            "intersects": overlap_w > 0.0 && overlap_h > 0.0,
            "width": r2(overlap_w), "height": r2(overlap_h), "area": r2(overlap_w * overlap_h),
        },
        "segments": segments,
    });
    if !insets.is_null() {
        value["insets"] = insets;
    }
    value
}

fn edges(rect: CanopyRect) -> (f64, f64, f64, f64) {
    (rect.x, rect.x + rect.width, rect.y, rect.y + rect.height)
}

/// Space between two intervals; negative = their overlap.
fn axis_gap(a0: f64, a1: f64, b0: f64, b1: f64) -> f64 {
    if b0 >= a1 {
        b0 - a1
    } else if a0 >= b1 {
        a0 - b1
    } else {
        -(a1.min(b1) - a0.max(b0))
    }
}

fn r2(value: f64) -> f64 {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// The text of every distance chip Canopy draws (`measure`, `spacing`, rulers): CSS px
/// with at most one decimal, no trailing `.0`, always with the unit (`24px`, `4.5px`;
/// `3.99` reads as `4px`). Only the drawn text: the numbers of a report keep two decimals.
pub fn canopy_distance_label(px: f64) -> String {
    let rounded = (px * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{}px", rounded as i64)
    } else {
        format!("{rounded}px")
    }
}

/// [`canopy_distance_label`] for an offset: the sign is always written (`+6px`, `-7.5px`).
pub fn canopy_offset_label(px: f64) -> String {
    let label = canopy_distance_label(px);
    if label.starts_with('-') || label == "0px" {
        label
    } else {
        format!("+{label}")
    }
}

fn rect_json(rect: CanopyRect) -> Value {
    json!({"x": r2(rect.x), "y": r2(rect.y), "width": r2(rect.width), "height": r2(rect.height)})
}

/// sRGB color with straight alpha (0..=1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CanopyRgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}
impl CanopyRgba {
    pub fn from_array(value: &[f64]) -> Option<Self> {
        let channel = |v: f64| v.is_finite().then(|| v.clamp(0.0, 255.0));
        match value {
            [r, g, b] => Some(Self {
                r: channel(*r)?,
                g: channel(*g)?,
                b: channel(*b)?,
                a: 1.0,
            }),
            [r, g, b, a] if a.is_finite() => Some(Self {
                r: channel(*r)?,
                g: channel(*g)?,
                b: channel(*b)?,
                a: a.clamp(0.0, 1.0),
            }),
            _ => None,
        }
    }
    /// Source-over compositing on `background`.
    pub fn over(self, background: Self) -> Self {
        let a = self.a + background.a * (1.0 - self.a);
        if a <= 0.0 {
            return Self {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
        }
        let mix = |c: f64, bc: f64| (c * self.a + bc * background.a * (1.0 - self.a)) / a;
        Self {
            r: mix(self.r, background.r),
            g: mix(self.g, background.g),
            b: mix(self.b, background.b),
            a,
        }
    }
    fn bytes(self) -> [u8; 3] {
        [self.r, self.g, self.b].map(|c| c.round().clamp(0.0, 255.0) as u8)
    }
    pub fn hex(self) -> String {
        let [r, g, b] = self.bytes();
        if self.a < 1.0 {
            let a = (self.a * 255.0).round() as u8;
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}")
        }
    }
    fn hsl(self) -> [i64; 3] {
        let [r, g, b] = self.bytes().map(|c| c as f64 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) / 2.0;
        let d = max - min;
        if d == 0.0 {
            return [0, 0, (l * 100.0).round() as i64];
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } * 60.0;
        [
            h.round() as i64 % 360,
            (s * 100.0).round() as i64,
            (l * 100.0).round() as i64,
        ]
    }
    pub fn report(self) -> Value {
        let [r, g, b] = self.bytes();
        json!({"hex": self.hex(), "rgb": [r, g, b], "hsl": self.hsl(), "alpha": r2(self.a)})
    }
    fn luminance(self) -> f64 {
        let channel = |c: f64| {
            let c = c / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }
}

/// WCAG 2.2 contrast of `text` over an opaque `background`, with AA/AAA verdicts for the
/// text size (large = ≥ 24 px, or ≥ 18.66 px at weight ≥ 700).
pub fn contrast_report(
    text: CanopyRgba,
    background: CanopyRgba,
    font_px: f64,
    weight: f64,
) -> Value {
    let white = CanopyRgba {
        r: 255.0,
        g: 255.0,
        b: 255.0,
        a: 1.0,
    };
    let background = if background.a < 1.0 {
        background.over(white)
    } else {
        background
    };
    let text = if text.a < 1.0 {
        text.over(background)
    } else {
        text
    };
    let (hi, lo) = {
        let (a, b) = (text.luminance(), background.luminance());
        if a >= b { (a, b) } else { (b, a) }
    };
    let ratio = (hi + 0.05) / (lo + 0.05);
    let large = font_px >= 24.0 || (font_px >= 18.66 && weight >= 700.0);
    let (aa, aaa) = if large { (3.0, 4.5) } else { (4.5, 7.0) };
    json!({
        "ratio": r2(ratio),
        "large": large,
        "aa": ratio >= aa,
        "aaa": ratio >= aaa,
        "text": text.hex(),
        "background": background.hex(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BreakpointKind {
    Min,
    Max,
}

/// Width breakpoints (px) in one media condition; `em`/`rem` use `root_px`.
pub fn parse_media_breakpoints(condition: &str, root_px: f64) -> Vec<(f64, BreakpointKind)> {
    let lower = condition.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut rest = lower.as_str();
    while let Some(start) = rest.find('(') {
        let Some(len) = rest[start + 1..].find(')') else {
            break;
        };
        let group = rest[start + 1..start + 1 + len].trim();
        rest = &rest[start + 1 + len + 1..];
        if let Some(value) = group.strip_prefix("min-width") {
            if let Some(px) = value
                .trim_start()
                .strip_prefix(':')
                .and_then(|v| length_px(v, root_px))
            {
                out.push((px, BreakpointKind::Min));
            }
            continue;
        }
        if let Some(value) = group.strip_prefix("max-width") {
            if let Some(px) = value
                .trim_start()
                .strip_prefix(':')
                .and_then(|v| length_px(v, root_px))
            {
                out.push((px, BreakpointKind::Max));
            }
            continue;
        }
        // Range syntax: `width >= 40em`, `600px < width`, `400px <= width <= 700px`.
        let Some(at) = find_word(group, "width") else {
            continue;
        };
        let left = group[..at].trim();
        let right = group[at + "width".len()..].trim();
        if let Some((value, op)) = split_left(left)
            && let Some(px) = length_px(value, root_px)
        {
            out.push((
                px,
                if op.starts_with('<') {
                    BreakpointKind::Min
                } else {
                    BreakpointKind::Max
                },
            ));
        }
        if let Some((op, value)) = split_right(right)
            && let Some(px) = length_px(value, root_px)
        {
            out.push((
                px,
                if op.starts_with('>') {
                    BreakpointKind::Min
                } else {
                    BreakpointKind::Max
                },
            ));
        }
    }
    out
}

fn find_word(text: &str, word: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = text[from..].find(word) {
        let at = from + found;
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '-'));
        if boundary(before) && boundary(after) {
            return Some(at);
        }
        from = at + word.len();
    }
    None
}

const RANGE_OPS: [&str; 4] = ["<=", ">=", "<", ">"];

fn split_left(text: &str) -> Option<(&str, &str)> {
    RANGE_OPS
        .iter()
        .find_map(|op| text.strip_suffix(op).map(|value| (value.trim(), *op)))
}

fn split_right(text: &str) -> Option<(&str, &str)> {
    RANGE_OPS
        .iter()
        .find_map(|op| text.strip_prefix(op).map(|value| (*op, value.trim())))
}

fn length_px(text: &str, root_px: f64) -> Option<f64> {
    let text = text.trim();
    let (number, factor) = if let Some(n) = text.strip_suffix("rem") {
        (n, root_px)
    } else if let Some(n) = text.strip_suffix("em") {
        (n, root_px)
    } else {
        (text.strip_suffix("px")?, 1.0)
    };
    let value: f64 = number.trim().parse().ok()?;
    (value.is_finite() && value > 0.0).then(|| r2(value * factor))
}

/// Breakpoint list (sorted, deduplicated), the range the viewport is in and source counts.
pub fn summarize_breakpoints(
    conditions: &[String],
    root_px: f64,
    viewport_width: f64,
    unreadable_sheets: u32,
) -> Value {
    let mut points: Vec<(f64, BreakpointKind)> = conditions
        .iter()
        .flat_map(|condition| parse_media_breakpoints(condition, root_px))
        .collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut list: Vec<(f64, Vec<BreakpointKind>, u32)> = Vec::new();
    for (px, kind) in points {
        match list.last_mut() {
            Some((last, kinds, rules)) if *last == px => {
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                    kinds.sort_by_key(|k| *k == BreakpointKind::Max);
                }
                *rules += 1;
            }
            _ => list.push((px, vec![kind], 1)),
        }
    }
    let above = list
        .iter()
        .rev()
        .find(|(px, ..)| *px <= viewport_width)
        .map(|(px, ..)| *px);
    let below = list
        .iter()
        .find(|(px, ..)| *px > viewport_width)
        .map(|(px, ..)| *px);
    json!({
        "breakpoints": list.iter().map(|(px, kinds, rules)| json!({"px": px, "kinds": kinds, "rules": rules})).collect::<Vec<_>>(),
        "current": {"width": r2(viewport_width), "above": above, "below": below},
        "unreadableStylesheets": unreadable_sheets,
    })
}

/// One sampled color of the page with its painted weight (area) and use.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PaletteSample {
    pub c: [f64; 4],
    pub w: f64,
    #[serde(rename = "u")]
    pub usage: String,
}

/// The `limit` most painted colors (alpha < 0.5 ignored), with share and uses.
pub fn palette_summary(samples: &[PaletteSample], limit: usize) -> Value {
    let mut colors: Vec<(String, [u8; 3], f64, Vec<String>)> = Vec::new();
    let mut total = 0.0;
    for sample in samples {
        let Some(color) = CanopyRgba::from_array(&sample.c) else {
            continue;
        };
        if color.a < 0.5 || !sample.w.is_finite() || sample.w <= 0.0 {
            continue;
        }
        let opaque = CanopyRgba { a: 1.0, ..color };
        let hex = opaque.hex();
        total += sample.w;
        match colors.iter_mut().find(|(h, ..)| *h == hex) {
            Some((_, _, weight, uses)) => {
                *weight += sample.w;
                if !uses.contains(&sample.usage) {
                    uses.push(sample.usage.clone());
                    uses.sort();
                }
            }
            None => colors.push((hex, opaque.bytes(), sample.w, vec![sample.usage.clone()])),
        }
    }
    colors.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let distinct = colors.len();
    let list: Vec<Value> = colors
        .into_iter()
        .take(limit)
        .map(|(hex, rgb, weight, uses)| {
            json!({"hex": hex, "rgb": rgb, "share": r2(weight / total), "uses": uses})
        })
        .collect();
    json!({"colors": list, "distinct": distinct, "truncated": distinct > limit})
}

/// Page signals collected by the probe for technology detection (all bounded).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TechFingerprint {
    pub scripts: Vec<String>,
    pub links: Vec<String>,
    pub head: String,
    pub html: String,
    pub markers: Vec<String>,
    pub generator: Vec<String>,
    pub versions: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Technology {
    pub category: &'static str,
    pub name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// Technologies detected from the fingerprint (port of Canopy Ruler's rules).
pub fn detect_technologies(fingerprint: &TechFingerprint) -> Vec<Technology> {
    let lower = |items: &[String]| {
        items
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect::<Vec<_>>()
    };
    let scripts = lower(&fingerprint.scripts);
    let links = lower(&fingerprint.links);
    let generator = lower(&fingerprint.generator);
    let head = fingerprint.head.to_ascii_lowercase();
    let html = fingerprint.html.to_ascii_lowercase();
    let mut found: Vec<Technology> = Vec::new();
    for rule in TECH_RULES {
        let matched = rule.signals.iter().any(|signal| match signal {
            Signal::Script(p) => scripts.iter().any(|s| s.contains(p)),
            Signal::Link(p) => links.iter().any(|s| s.contains(p)),
            Signal::Head(p) => head.contains(p),
            Signal::Html(p) => html.contains(p),
            Signal::Marker(name) => fingerprint.markers.iter().any(|m| m == name),
            Signal::Generator(p) => generator.iter().any(|g| g.contains(p)),
        });
        if !matched || found.iter().any(|t| t.name == rule.name) {
            continue;
        }
        let version = rule
            .version
            .and_then(|key| fingerprint.versions.get(key).cloned())
            .or_else(|| generator_version(&generator, rule))
            .filter(|v| {
                v.len() <= 32
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))
            });
        found.push(Technology {
            category: rule.category,
            name: rule.name,
            version,
        });
    }
    found
}

fn generator_version(generator: &[String], rule: &TechRule) -> Option<String> {
    rule.signals.iter().find_map(|signal| match signal {
        Signal::Generator(pattern) => generator.iter().find_map(|g| {
            let rest = &g[g.find(pattern)? + pattern.len()..];
            let token = rest.split_whitespace().next()?;
            token
                .starts_with(|c: char| c.is_ascii_digit())
                .then(|| token.to_string())
        }),
        _ => None,
    })
}

enum Signal {
    Script(&'static str),
    Link(&'static str),
    Head(&'static str),
    Html(&'static str),
    Marker(&'static str),
    Generator(&'static str),
}
use Signal::{Generator as G, Head as H, Html as M, Link as L, Marker as K, Script as S};

struct TechRule {
    category: &'static str,
    name: &'static str,
    version: Option<&'static str>,
    signals: &'static [Signal],
}
const fn rule(category: &'static str, name: &'static str, signals: &'static [Signal]) -> TechRule {
    TechRule {
        category,
        name,
        version: None,
        signals,
    }
}
const fn versioned(
    category: &'static str,
    name: &'static str,
    key: &'static str,
    signals: &'static [Signal],
) -> TechRule {
    TechRule {
        category,
        name,
        version: Some(key),
        signals,
    }
}

const ANALYTICS: &str = "Analytics";
const TAGS: &str = "Tag managers";
const FRAMEWORKS: &str = "JavaScript frameworks";
const LIBRARIES: &str = "JavaScript libraries";
const UI: &str = "UI frameworks";
const CMS: &str = "CMS";
const SSG: &str = "Static site generators";
const SHOP: &str = "E-commerce";
const CDN: &str = "CDN";
const HOSTING: &str = "Hosting";
const FONTS: &str = "Fonts";
const SEARCH: &str = "Search";
const SECURITY: &str = "Security";
const PAYMENTS: &str = "Payments";
const BUILD: &str = "Build tools";
const CHAT: &str = "Live chat";

/// Ported from Canopy Ruler's `detectTechnologies` with English categories. Fixed on the
/// way: gtag.js alone is not Google Tag Manager, and no rule matches body text.
const TECH_RULES: &[TechRule] = &[
    rule(
        ANALYTICS,
        "Google Analytics",
        &[
            S("googletagmanager.com/gtag/js"),
            S("google-analytics.com"),
            H("google-analytics.com"),
            K("ga"),
        ],
    ),
    rule(
        ANALYTICS,
        "Facebook Pixel",
        &[S("connect.facebook.net"), K("fbq")],
    ),
    rule(ANALYTICS, "Hotjar", &[S("hotjar"), K("hotjar")]),
    rule(
        ANALYTICS,
        "Microsoft Clarity",
        &[S("clarity.ms"), K("clarity")],
    ),
    rule(ANALYTICS, "Mixpanel", &[S("mixpanel"), K("mixpanel")]),
    rule(ANALYTICS, "Amplitude", &[S("amplitude"), K("amplitude")]),
    rule(ANALYTICS, "FullStory", &[S("fullstory")]),
    rule(ANALYTICS, "Mouseflow", &[S("mouseflow")]),
    rule(ANALYTICS, "Fathom", &[S("usefathom")]),
    rule(ANALYTICS, "PostHog", &[S("posthog"), K("posthog")]),
    rule(ANALYTICS, "Plausible", &[S("plausible.io")]),
    rule(ANALYTICS, "Matomo", &[S("matomo"), S("piwik"), K("matomo")]),
    rule(
        ANALYTICS,
        "Vercel Analytics",
        &[S("/_vercel/insights"), S("va.vercel-scripts.com")],
    ),
    rule(
        TAGS,
        "Google Tag Manager",
        &[
            S("googletagmanager.com/gtm.js"),
            H("googletagmanager.com/gtm.js"),
            K("gtm"),
        ],
    ),
    rule(TAGS, "Tealium", &[S("tealium")]),
    rule(TAGS, "Adobe Launch", &[S("assets.adobedtm.com")]),
    rule(TAGS, "Segment", &[S("cdn.segment.com")]),
    versioned(
        FRAMEWORKS,
        "React",
        "react",
        &[K("react"), M("data-reactroot")],
    ),
    versioned(FRAMEWORKS, "Vue.js", "vue", &[K("vue"), M("data-v-app")]),
    versioned(
        FRAMEWORKS,
        "Angular",
        "angular",
        &[M("ng-version="), K("angular")],
    ),
    versioned(
        FRAMEWORKS,
        "Next.js",
        "next",
        &[S("/_next/"), M("id=\"__next\""), K("next")],
    ),
    rule(
        FRAMEWORKS,
        "Nuxt",
        &[S("/_nuxt/"), M("id=\"__nuxt\""), K("nuxt")],
    ),
    rule(FRAMEWORKS, "SvelteKit", &[M("data-sveltekit")]),
    rule(FRAMEWORKS, "Svelte", &[M("class=\"svelte-"), K("svelte")]),
    rule(
        FRAMEWORKS,
        "Ember.js",
        &[K("ember"), M("ember-application")],
    ),
    rule(FRAMEWORKS, "Alpine.js", &[K("alpine"), S("alpinejs")]),
    rule(FRAMEWORKS, "Astro", &[M("<astro-island"), G("astro")]),
    rule(FRAMEWORKS, "Gatsby", &[M("id=\"___gatsby\""), G("gatsby")]),
    rule(FRAMEWORKS, "Preact", &[K("preact")]),
    rule(FRAMEWORKS, "Qwik", &[M("q:container")]),
    rule(FRAMEWORKS, "Remix", &[K("remix")]),
    rule(FRAMEWORKS, "Inertia.js", &[M("data-page=")]),
    rule(FRAMEWORKS, "Lit", &[K("lit")]),
    rule(SSG, "Hugo", &[G("hugo")]),
    rule(SSG, "Jekyll", &[G("jekyll")]),
    rule(SSG, "Docusaurus", &[G("docusaurus")]),
    rule(SSG, "VitePress", &[G("vitepress"), K("vitepress")]),
    rule(SSG, "Eleventy", &[G("eleventy")]),
    rule(
        CMS,
        "WordPress",
        &[
            G("wordpress"),
            S("/wp-content/"),
            S("/wp-includes/"),
            L("/wp-content/"),
        ],
    ),
    rule(CMS, "Drupal", &[G("drupal"), K("drupal")]),
    rule(CMS, "Joomla", &[G("joomla")]),
    rule(CMS, "Ghost", &[G("ghost")]),
    rule(CMS, "Wix", &[G("wix.com"), S("static.parastorage.com")]),
    rule(CMS, "Squarespace", &[G("squarespace"), S("squarespace")]),
    rule(CMS, "Webflow", &[G("webflow"), M("data-wf-page")]),
    rule(SHOP, "Shopify", &[S("cdn.shopify.com"), K("shopify")]),
    rule(SHOP, "WooCommerce", &[S("woocommerce"), L("woocommerce")]),
    versioned(LIBRARIES, "jQuery", "jquery", &[K("jquery")]),
    rule(LIBRARIES, "jQuery UI", &[K("jqueryui")]),
    rule(LIBRARIES, "Lodash", &[K("lodash")]),
    rule(LIBRARIES, "Moment.js", &[K("moment")]),
    rule(LIBRARIES, "Day.js", &[K("dayjs")]),
    rule(LIBRARIES, "D3.js", &[K("d3")]),
    rule(LIBRARIES, "Chart.js", &[K("chartjs")]),
    rule(LIBRARIES, "Three.js", &[K("three")]),
    rule(LIBRARIES, "GSAP", &[K("gsap")]),
    rule(LIBRARIES, "Swiper", &[K("swiper"), L("swiper")]),
    rule(LIBRARIES, "Prism", &[K("prism")]),
    rule(LIBRARIES, "Highlight.js", &[K("hljs")]),
    rule(LIBRARIES, "Axios", &[K("axios")]),
    rule(LIBRARIES, "core-js", &[K("corejs")]),
    rule(LIBRARIES, "Zone.js", &[K("zone")]),
    rule(LIBRARIES, "Popper", &[K("popper")]),
    rule(LIBRARIES, "Socket.IO", &[S("socket.io")]),
    versioned(
        UI,
        "Bootstrap",
        "bootstrap",
        &[L("bootstrap"), S("bootstrap"), K("bootstrap")],
    ),
    rule(UI, "Tailwind CSS", &[K("tailwind")]),
    rule(
        UI,
        "Font Awesome",
        &[L("font-awesome"), L("fontawesome"), S("fontawesome")],
    ),
    rule(UI, "Bulma", &[L("bulma")]),
    rule(UI, "Materialize", &[L("materialize")]),
    rule(
        UI,
        "Foundation",
        &[L("foundation.min.css"), K("foundation")],
    ),
    rule(UI, "Ant Design", &[M("class=\"ant-")]),
    rule(UI, "Chakra UI", &[M("chakra-")]),
    rule(UI, "MUI", &[M("class=\"mui")]),
    rule(UI, "Vuetify", &[M("v-application")]),
    rule(CDN, "Cloudflare", &[S("/cdn-cgi/"), K("cloudflare")]),
    rule(
        CDN,
        "jsDelivr",
        &[S("cdn.jsdelivr.net"), L("cdn.jsdelivr.net")],
    ),
    rule(CDN, "unpkg", &[S("unpkg.com"), L("unpkg.com")]),
    rule(
        CDN,
        "cdnjs",
        &[S("cdnjs.cloudflare.com"), L("cdnjs.cloudflare.com")],
    ),
    rule(CDN, "Google Hosted Libraries", &[S("ajax.googleapis.com")]),
    rule(
        CDN,
        "Amazon CloudFront",
        &[S("cloudfront.net"), L("cloudfront.net")],
    ),
    rule(
        HOSTING,
        "Vercel",
        &[S("/_vercel/"), S("vercel-scripts.com")],
    ),
    rule(HOSTING, "Netlify", &[S("netlify"), K("netlify")]),
    rule(HOSTING, "Firebase", &[S("firebase"), K("firebase")]),
    rule(HOSTING, "Supabase", &[S("supabase")]),
    rule(
        FONTS,
        "Google Fonts",
        &[L("fonts.googleapis.com"), L("fonts.gstatic.com")],
    ),
    rule(
        FONTS,
        "Adobe Fonts",
        &[L("use.typekit.net"), S("use.typekit.net")],
    ),
    rule(FONTS, "Bunny Fonts", &[L("fonts.bunny.net")]),
    rule(
        SEARCH,
        "Algolia",
        &[S("algolia"), L("algolia"), K("algolia")],
    ),
    rule(
        SEARCH,
        "Algolia DocSearch",
        &[S("docsearch"), L("docsearch")],
    ),
    rule(
        SECURITY,
        "Cloudflare Turnstile",
        &[S("challenges.cloudflare.com/turnstile")],
    ),
    rule(SECURITY, "reCAPTCHA", &[S("recaptcha"), K("grecaptcha")]),
    rule(SECURITY, "hCaptcha", &[S("hcaptcha")]),
    rule(PAYMENTS, "Stripe", &[S("js.stripe.com"), K("stripe")]),
    rule(PAYMENTS, "PayPal", &[S("paypal.com/sdk"), K("paypal")]),
    rule(BUILD, "Vite", &[S("/@vite/"), K("vite")]),
    rule(BUILD, "webpack", &[K("webpack")]),
    rule(CHAT, "Intercom", &[S("intercom"), K("intercom")]),
    rule(CHAT, "Crisp", &[S("crisp.chat")]),
    rule(CHAT, "Zendesk", &[S("zdassets.com")]),
];

/// Device pixel of a CSS viewport point in an OSR frame `frame_w`×`frame_h` whose CSS
/// viewport is `css_w`×`css_h`; `None` outside the frame.
pub fn frame_pixel(
    frame_w: u32,
    frame_h: u32,
    css_w: f64,
    css_h: f64,
    x: f64,
    y: f64,
) -> Option<(u32, u32)> {
    if css_w <= 0.0 || css_h <= 0.0 || !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
        return None;
    }
    let px = (x * frame_w as f64 / css_w).floor();
    let py = (y * frame_h as f64 / css_h).floor();
    (px < frame_w as f64 && py < frame_h as f64).then_some((px as u32, py as u32))
}

/// Spec 041 R4: axis of `canopy align` (`x` compares horizontal positions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignAxis {
    X,
    Y,
}
impl AlignAxis {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
        }
    }
}

/// Spec 041 R4: which edge (or the center) of each box is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignMode {
    Start,
    Center,
    End,
}
impl AlignMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
        }
    }
}

/// One element of an `align` side: its ref (when it has one) and document rect.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignElement {
    pub reference: Option<String>,
    pub rect: CanopyRect,
}

/// The compared coordinate of a box: left/top edge, center or right/bottom edge.
pub fn align_coordinate(rect: CanopyRect, axis: AlignAxis, mode: AlignMode) -> f64 {
    let (start, size) = match axis {
        AlignAxis::X => (rect.x, rect.width),
        AlignAxis::Y => (rect.y, rect.height),
    };
    match mode {
        AlignMode::Start => start,
        AlignMode::Center => start + size / 2.0,
        AlignMode::End => start + size,
    }
}

/// Spec 041 R4: pair the two sides and report `to − from` per pair. One `from` element is
/// compared with every `to` element (a header label against the cells of its column);
/// equal counts pair by index; anything else is `INVALID_ARGUMENT`. The summary covers
/// every pair even when the listed pairs stop at `limit`.
pub fn align_pairs(
    from: &[AlignElement],
    to: &[AlignElement],
    axis: AlignAxis,
    mode: AlignMode,
    tolerance: Option<f64>,
    limit: usize,
) -> Result<Value, crate::CommandError> {
    use crate::CommandError;
    if from.is_empty() || to.is_empty() {
        let side = if from.is_empty() { "from" } else { "to" };
        return Err(CommandError::new(
            "NO_MATCH",
            format!("align `{side}` matches no visible element"),
        ));
    }
    let (pairing, pairs): (&str, Vec<(&AlignElement, &AlignElement)>) = if from.len() == 1 {
        ("oneToMany", to.iter().map(|b| (&from[0], b)).collect())
    } else if from.len() == to.len() {
        ("byIndex", from.iter().zip(to.iter()).collect())
    } else {
        return Err(CommandError::invalid_argument(format!(
            "align pairs one `from` with every `to`, or equal counts by index; `from` matched {} \
             and `to` {} elements (narrow `from` to one element or make both sides match the \
             same count)",
            from.len(),
            to.len()
        )));
    };
    let round = |value: f64| (value * 100.0).round() / 100.0;
    let side = |element: &AlignElement, coordinate: f64| json!({"ref": element.reference, "coordinate": round(coordinate)});
    let deltas: Vec<f64> = pairs
        .iter()
        .map(|(a, b)| {
            round(align_coordinate(b.rect, axis, mode))
                - round(align_coordinate(a.rect, axis, mode))
        })
        .map(round)
        .collect();
    let listed: Vec<Value> = pairs
        .iter()
        .zip(&deltas)
        .take(limit)
        .map(|((a, b), delta)| {
            json!({
                "from": side(a, align_coordinate(a.rect, axis, mode)),
                "to": side(b, align_coordinate(b.rect, axis, mode)),
                "delta": delta,
            })
        })
        .collect();
    let max_abs = deltas.iter().fold(0.0_f64, |acc, d| acc.max(d.abs()));
    let min = deltas.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = deltas.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let mean = deltas.iter().sum::<f64>() / deltas.len() as f64;
    let mut summary = json!({
        "pairs": deltas.len(),
        "maxAbsDelta": round(max_abs),
        "minDelta": round(min),
        "maxDelta": round(max),
        "meanDelta": round(mean),
    });
    if let Some(tolerance) = tolerance {
        let within = deltas
            .iter()
            .filter(|d| d.abs() <= tolerance + 1e-9)
            .count();
        summary["tolerance"] = json!(tolerance);
        summary["withinTolerance"] = json!(within);
        summary["allWithinTolerance"] = json!(within == deltas.len());
    }
    Ok(json!({
        "axis": axis.as_str(),
        "mode": mode.as_str(),
        "pairing": pairing,
        "pairs": listed,
        "total": deltas.len(),
        "truncated": deltas.len() > listed.len(),
        "summary": summary,
        "coordinates": "document CSS px; delta = to − from",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> CanopyRect {
        CanopyRect {
            x,
            y,
            width,
            height,
        }
    }

    fn rgba(r: f64, g: f64, b: f64, a: f64) -> CanopyRgba {
        CanopyRgba { r, g, b, a }
    }

    fn el(reference: &str, x: f64, y: f64, width: f64, height: f64) -> AlignElement {
        AlignElement {
            reference: Some(reference.into()),
            rect: rect(x, y, width, height),
        }
    }

    #[test]
    fn distance_labels_share_one_format() {
        assert_eq!(canopy_distance_label(24.0), "24px");
        assert_eq!(canopy_distance_label(127.86), "127.9px");
        assert_eq!(canopy_distance_label(3.99), "4px");
        assert_eq!(canopy_distance_label(4.46), "4.5px");
        assert_eq!(canopy_distance_label(-0.04), "0px");
        assert_eq!(canopy_offset_label(6.0), "+6px");
        assert_eq!(canopy_offset_label(-7.5), "-7.5px");
        assert_eq!(canopy_offset_label(0.0), "0px");
    }

    #[test]
    fn s041_r4_align_coordinates_per_axis_and_mode() {
        let r = rect(10.0, 20.0, 100.0, 40.0);
        assert_eq!(align_coordinate(r, AlignAxis::X, AlignMode::Start), 10.0);
        assert_eq!(align_coordinate(r, AlignAxis::X, AlignMode::Center), 60.0);
        assert_eq!(align_coordinate(r, AlignAxis::X, AlignMode::End), 110.0);
        assert_eq!(align_coordinate(r, AlignAxis::Y, AlignMode::Start), 20.0);
        assert_eq!(align_coordinate(r, AlignAxis::Y, AlignMode::Center), 40.0);
        assert_eq!(align_coordinate(r, AlignAxis::Y, AlignMode::End), 60.0);
    }

    #[test]
    fn s041_r4_one_header_against_every_cell_of_its_column() {
        // Header label centred 7.5 px right of the cells (a scrollbar gutter of 15 px).
        let header = [el("r1", 107.5, 0.0, 100.0, 20.0)];
        let cells = [
            el("r2", 100.0, 30.0, 100.0, 20.0),
            el("r3", 100.0, 60.0, 100.0, 20.0),
            el("r4", 100.5, 90.0, 100.0, 20.0),
        ];
        let out = align_pairs(
            &header,
            &cells,
            AlignAxis::X,
            AlignMode::Center,
            Some(1.0),
            2,
        )
        .unwrap();
        assert_eq!(out["pairing"], "oneToMany");
        assert_eq!(out["axis"], "x");
        assert_eq!(out["mode"], "center");
        assert_eq!(out["total"], 3);
        assert_eq!(out["truncated"], true);
        let pairs = out["pairs"].as_array().unwrap();
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0]["from"]["ref"], "r1");
        assert_eq!(pairs[0]["from"]["coordinate"], 157.5);
        assert_eq!(pairs[0]["to"]["ref"], "r2");
        assert_eq!(pairs[0]["to"]["coordinate"], 150.0);
        assert_eq!(pairs[0]["delta"], -7.5);
        let summary = &out["summary"];
        assert_eq!(
            summary["maxAbsDelta"], 7.5,
            "summary covers the pair past the limit too"
        );
        assert_eq!(summary["minDelta"], -7.5);
        assert_eq!(summary["maxDelta"], -7.0);
        assert_eq!(summary["tolerance"], 1.0);
        assert_eq!(summary["withinTolerance"], 0);
        assert_eq!(summary["allWithinTolerance"], false);
    }

    #[test]
    fn s041_r4_equal_counts_pair_by_index_and_others_fail() {
        let a = [
            el("r1", 0.0, 10.0, 10.0, 10.0),
            el("r2", 0.0, 40.0, 10.0, 10.0),
        ];
        let b = [
            el("r3", 50.0, 10.0, 10.0, 10.0),
            el("r4", 50.0, 40.2, 10.0, 10.0),
        ];
        let out = align_pairs(&a, &b, AlignAxis::Y, AlignMode::Start, Some(0.5), 50).unwrap();
        assert_eq!(out["pairing"], "byIndex");
        assert_eq!(out["pairs"][1]["from"]["ref"], "r2");
        assert_eq!(out["pairs"][1]["to"]["ref"], "r4");
        assert_eq!(out["pairs"][1]["delta"], 0.2);
        assert_eq!(out["summary"]["allWithinTolerance"], true);
        assert_eq!(out["summary"]["withinTolerance"], 2);
        let no_tolerance = align_pairs(&a, &b, AlignAxis::Y, AlignMode::Start, None, 50).unwrap();
        assert!(no_tolerance["summary"].get("allWithinTolerance").is_none());
        let three = [a[0].clone(), a[1].clone(), b[0].clone()];
        let error = align_pairs(&three, &b, AlignAxis::X, AlignMode::Center, None, 50).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(
            error.message.contains("3") && error.message.contains("2"),
            "{}",
            error.message
        );
        let empty = align_pairs(&[], &b, AlignAxis::X, AlignMode::Center, None, 50).unwrap_err();
        assert_eq!(empty.code, "NO_MATCH");
    }

    #[test]
    fn s015_measure_side_by_side_gap_and_edges() {
        // Two 100×40 buttons 24 px apart on the same row.
        let value = measure_rects(
            rect(10.0, 20.0, 100.0, 40.0),
            rect(134.0, 20.0, 100.0, 40.0),
        );
        assert_eq!(value["gap"]["horizontal"], 24.0);
        assert_eq!(value["gap"]["vertical"], -40.0, "full vertical overlap");
        assert_eq!(value["relation"], "left-of");
        assert_eq!(value["edges"]["top"], 0.0);
        assert_eq!(value["edges"]["left"], 124.0);
        assert_eq!(value["centers"]["dx"], 124.0);
        assert_eq!(value["centers"]["distance"], 124.0);
        assert_eq!(value["overlap"]["intersects"], false);
        let segments = value["segments"].as_array().unwrap();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0]["label"], "24px");
        assert_eq!(segments[0]["x1"], 110.0);
        assert_eq!(segments[0]["x2"], 134.0);
        assert_eq!(
            segments[0]["y1"], 40.0,
            "middle of the shared vertical span"
        );
    }

    #[test]
    fn s015_measure_stacked_diagonal_inside_and_points() {
        let below = measure_rects(rect(0.0, 0.0, 50.0, 10.0), rect(0.0, 26.0, 50.0, 10.0));
        assert_eq!(below["gap"]["vertical"], 16.0);
        assert_eq!(below["relation"], "above");
        let diagonal = measure_rects(rect(0.0, 0.0, 10.0, 10.0), rect(40.0, 30.0, 10.0, 10.0));
        assert_eq!(diagonal["gap"]["horizontal"], 30.0);
        assert_eq!(diagonal["gap"]["vertical"], 20.0);
        assert_eq!(diagonal["segments"].as_array().unwrap().len(), 2);
        let inside = measure_rects(rect(0.0, 0.0, 100.0, 100.0), rect(10.0, 20.0, 30.0, 40.0));
        assert_eq!(inside["relation"], "contains");
        assert_eq!(inside["overlap"]["area"], 1200.0);
        let insets = inside["insets"].clone();
        assert_eq!(
            insets,
            json!({"top":20.0,"right":60.0,"bottom":40.0,"left":10.0})
        );
        assert_eq!(inside["segments"].as_array().unwrap().len(), 4);
        let points = measure_rects(rect(0.0, 0.0, 0.0, 0.0), rect(3.0, 4.0, 0.0, 0.0));
        assert_eq!(points["centers"]["distance"], 5.0);
        let overlapping = measure_rects(rect(0.0, 0.0, 20.0, 20.0), rect(10.0, 10.0, 20.0, 20.0));
        assert_eq!(overlapping["relation"], "overlapping");
        assert_eq!(overlapping["overlap"]["width"], 10.0);
    }

    #[test]
    fn s015_color_formats_and_composite() {
        let canal = rgba(35.0, 111.0, 122.0, 1.0);
        let report = canal.report();
        assert_eq!(report["hex"], "#236f7a");
        assert_eq!(report["rgb"], json!([35, 111, 122]));
        assert_eq!(report["hsl"], json!([188, 55, 31]));
        let half = rgba(0.0, 0.0, 0.0, 0.5).over(rgba(255.0, 255.0, 255.0, 1.0));
        assert_eq!(half.hex(), "#808080");
        assert_eq!(rgba(255.0, 0.0, 0.0, 0.5).report()["hex"], "#ff000080");
        assert_eq!(CanopyRgba::from_array(&[1.0, 2.0, 3.0]).unwrap().a, 1.0);
        assert!(CanopyRgba::from_array(&[1.0]).is_none());
    }

    #[test]
    fn s015_contrast_levels_follow_wcag() {
        let black = rgba(0.0, 0.0, 0.0, 1.0);
        let white = rgba(255.0, 255.0, 255.0, 1.0);
        let report = contrast_report(black, white, 16.0, 400.0);
        assert_eq!(report["ratio"], 21.0);
        assert_eq!(report["aa"], true);
        assert_eq!(report["aaa"], true);
        // #777 on white is 4.48: fails AA for body text, passes for large text.
        let grey = rgba(119.0, 119.0, 119.0, 1.0);
        let body = contrast_report(grey, white, 16.0, 400.0);
        assert_eq!(body["ratio"], 4.48);
        assert_eq!(body["aa"], false);
        let large = contrast_report(grey, white, 19.0, 700.0);
        assert_eq!(large["large"], true);
        assert_eq!(large["aa"], true);
        assert_eq!(large["aaa"], false);
        // Translucent text is composited on the background first.
        let faded = contrast_report(rgba(0.0, 0.0, 0.0, 0.5), white, 16.0, 400.0);
        assert!(faded["ratio"].as_f64().unwrap() < 4.5);
    }

    #[test]
    fn s015_media_breakpoints_parse_units_and_ranges() {
        use BreakpointKind::*;
        assert_eq!(
            parse_media_breakpoints("(min-width: 768px)", 16.0),
            [(768.0, Min)]
        );
        assert_eq!(
            parse_media_breakpoints(
                "screen and (min-width:40em) and (max-width: 1023.98px)",
                16.0
            ),
            [(640.0, Min), (1023.98, Max)]
        );
        assert_eq!(
            parse_media_breakpoints("(width >= 64rem)", 16.0),
            [(1024.0, Min)]
        );
        assert_eq!(
            parse_media_breakpoints("(width < 600px)", 16.0),
            [(600.0, Max)]
        );
        assert_eq!(
            parse_media_breakpoints("(400px <= width <= 700px)", 16.0),
            [(400.0, Min), (700.0, Max)]
        );
        assert!(parse_media_breakpoints("(min-height: 500px)", 16.0).is_empty());
        assert!(parse_media_breakpoints("print", 16.0).is_empty());
        assert!(parse_media_breakpoints("(prefers-color-scheme: dark)", 16.0).is_empty());
    }

    #[test]
    fn s015_breakpoint_summary_and_current_range() {
        let conditions = vec![
            "(min-width: 640px)".to_string(),
            "(min-width: 768px)".to_string(),
            "(min-width: 768px)".to_string(),
            "(max-width: 767.98px)".to_string(),
            "(min-width: 1024px)".to_string(),
        ];
        let value = summarize_breakpoints(&conditions, 16.0, 800.0, 2);
        let list = value["breakpoints"].as_array().unwrap();
        assert_eq!(list.len(), 4);
        assert_eq!(list[2], json!({"px":768.0,"kinds":["min"],"rules":2}));
        assert_eq!(
            value["current"],
            json!({"width":800.0,"above":768.0,"below":1024.0})
        );
        assert_eq!(value["unreadableStylesheets"], 2);
        let small = summarize_breakpoints(&conditions, 16.0, 320.0, 0);
        assert_eq!(small["current"]["above"], Value::Null);
    }

    #[test]
    fn s015_palette_ranks_by_painted_area() {
        let samples = vec![
            PaletteSample {
                c: [255.0, 255.0, 255.0, 1.0],
                w: 900.0,
                usage: "background".into(),
            },
            PaletteSample {
                c: [35.0, 111.0, 122.0, 1.0],
                w: 50.0,
                usage: "text".into(),
            },
            PaletteSample {
                c: [35.0, 111.0, 122.0, 1.0],
                w: 50.0,
                usage: "border".into(),
            },
            PaletteSample {
                c: [10.0, 10.0, 10.0, 0.2],
                w: 5000.0,
                usage: "background".into(),
            },
        ];
        let value = palette_summary(&samples, 1);
        assert_eq!(value["colors"][0]["hex"], "#ffffff");
        assert_eq!(value["colors"][0]["share"], 0.9);
        assert_eq!(value["truncated"], true);
        assert_eq!(value["distinct"], 2);
        let all = palette_summary(&samples, 8);
        assert_eq!(all["colors"][1]["uses"], json!(["border", "text"]));
    }

    #[test]
    fn s015_technologies_from_fingerprint() {
        let fingerprint = TechFingerprint {
            scripts: vec![
                "https://www.googletagmanager.com/gtag/js?id=G-ABC".into(),
                "/_next/static/chunks/main.js".into(),
            ],
            links: vec!["https://fonts.googleapis.com/css2?family=Inter".into()],
            head: String::new(),
            html: "<div id=\"__next\"></div>".into(),
            markers: vec!["react".into(), "jquery".into()],
            generator: vec!["WordPress 6.4".into()],
            versions: [("jquery".to_string(), "3.7.1".to_string())]
                .into_iter()
                .collect(),
        };
        let found = detect_technologies(&fingerprint);
        let has = |name: &str| found.iter().any(|t| t.name == name);
        assert!(has("Google Analytics"));
        // Canopy Ruler counted any googletagmanager.com URL as GTM; gtag.js alone is not GTM.
        assert!(!has("Google Tag Manager"));
        assert!(has("Next.js"));
        assert!(has("React"));
        assert!(has("Google Fonts"));
        assert!(has("WordPress"));
        let jquery = found.iter().find(|t| t.name == "jQuery").unwrap();
        assert_eq!(jquery.version.as_deref(), Some("3.7.1"));
        assert_eq!(jquery.category, "JavaScript libraries");
        assert!(!has("Vue.js"));
        assert_eq!(
            found
                .iter()
                .find(|t| t.name == "WordPress")
                .unwrap()
                .version
                .as_deref(),
            Some("6.4")
        );
        let gtm = TechFingerprint {
            scripts: vec!["https://www.googletagmanager.com/gtm.js?id=GTM-X".into()],
            ..Default::default()
        };
        assert!(
            detect_technologies(&gtm)
                .iter()
                .any(|t| t.name == "Google Tag Manager")
        );
        assert!(detect_technologies(&TechFingerprint::default()).is_empty());
    }

    #[test]
    fn s015_frame_pixel_maps_css_to_device_pixels() {
        assert_eq!(
            frame_pixel(1280, 800, 1280.0, 800.0, 10.0, 20.0),
            Some((10, 20))
        );
        assert_eq!(
            frame_pixel(2560, 1600, 1280.0, 800.0, 10.5, 20.0),
            Some((21, 40))
        );
        assert_eq!(frame_pixel(1280, 800, 1280.0, 800.0, 1280.0, 0.0), None);
        assert_eq!(frame_pixel(1280, 800, 1280.0, 800.0, -1.0, 0.0), None);
        assert_eq!(frame_pixel(1280, 800, 0.0, 800.0, 1.0, 1.0), None);
    }
}
