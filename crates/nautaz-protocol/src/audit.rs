//! Spec 043-B (R04, R06): local accessibility/responsive audit and the structured finding
//! model shared with the inspector (UI, later) and the evidence export of spec 044.
//!
//! Pure logic only. The CEF adapter runs a DOM probe that *observes* (names, `alt`,
//! labels, boxes, resolved colors and background layers); every pass/fail/review decision,
//! the contrast math, the stable locator and the fingerprint live here so they are tested
//! without a browser.
//!
//! Statuses: `pass`, `fail`, `review` (the rule applies but cannot be decided from what
//! is computable: gradients, background images, unresolved transparency, clipped content)
//! and `unsupported` (the value cannot be read in a form the rule understands, e.g. a
//! non-sRGB computed color). A missing element and a measurement out of range are
//! different results: the first is an error of the query (`NO_MATCH`), the second a `fail`.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_AUDIT_LIMIT: u32 = 50;
pub const MAX_AUDIT_LIMIT: u32 = 200;
/// Elements the probe inspects per document before it stops (`coverage.scanTruncated`).
pub const AUDIT_SCAN_CAP: u32 = 5_000;
/// Text sample kept per contrast finding (page content is untrusted data).
pub const AUDIT_SAMPLE_CHARS: usize = 40;
/// WCAG 2.2 SC 1.4.3 thresholds.
pub const CONTRAST_NORMAL_MIN: f64 = 4.5;
pub const CONTRAST_LARGE_MIN: f64 = 3.0;
/// Large text: at least 24 CSS px, or at least 18.66 CSS px (14 pt) and bold (≥ 700).
pub const LARGE_TEXT_PX: f64 = 24.0;
pub const LARGE_BOLD_TEXT_PX: f64 = 18.66;
/// Horizontal overflow tolerance (CSS px): sub-pixel layout rounding is not a defect.
pub const OVERFLOW_TOLERANCE_PX: f64 = 1.0;

/// One rule of the local inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditRule {
    pub id: &'static str,
    pub wcag: &'static str,
    pub severity: &'static str,
    pub checks: &'static str,
}

/// The local rule inventory (published in `capabilities.audit` and the skill docs).
pub const AUDIT_RULES: [AuditRule; 6] = [
    AuditRule {
        id: "name.interactive",
        wcag: "4.1.2",
        severity: "serious",
        checks: "buttons, links and ARIA widgets (not form fields) have a non-empty accessible name",
    },
    AuditRule {
        id: "img.alt",
        wcag: "1.1.1",
        severity: "serious",
        checks: "informative <img> has alt (or aria-label/labelledby); alt=\"\", role=presentation/none and aria-hidden are decorative and pass",
    },
    AuditRule {
        id: "form.label",
        wcag: "1.3.1, 3.3.2, 4.1.2",
        severity: "serious",
        checks: "form fields have a label (label element, aria-label, aria-labelledby or title); placeholder-only, broken aria-labelledby and <label for> without its field fail",
    },
    AuditRule {
        id: "overflow.document",
        wcag: "1.4.10",
        severity: "moderate",
        checks: "the document is not wider than the viewport (1 CSS px tolerance)",
    },
    AuditRule {
        id: "overflow.element",
        wcag: "1.4.10",
        severity: "moderate",
        checks: "visible elements do not extend past the viewport edges; fail when the document scrolls sideways, review when the overflow is clipped",
    },
    AuditRule {
        id: "contrast.text",
        wcag: "1.4.3",
        severity: "serious",
        checks: "text contrast from resolved solid colors: 4.5:1, or 3:1 for large text; gradients, images, opacity, blend modes and unresolved canvases are review",
    },
];

pub fn audit_rule(id: &str) -> Option<&'static AuditRule> {
    AUDIT_RULES.iter().find(|rule| rule.id == id)
}

/// `capabilities.audit`: the inventory, statuses, thresholds and frame coverage.
pub fn audit_capability() -> Value {
    json!({
        "statuses": ["pass", "fail", "review", "unsupported"],
        "rules": AUDIT_RULES.iter().map(|rule| json!({
            "id": rule.id, "wcag": rule.wcag, "severity": rule.severity, "checks": rule.checks,
        })).collect::<Vec<_>>(),
        "contrast": {
            "formula": "(L1 + 0.05) / (L2 + 0.05), linear sRGB relative luminance",
            "normal": CONTRAST_NORMAL_MIN,
            "large": CONTRAST_LARGE_MIN,
            "largeText": "≥ 24 CSS px, or ≥ 18.66 CSS px at weight ≥ 700",
            "background": "DOM ancestry; positioned overlap is not detected",
        },
        "limit": {"default": DEFAULT_AUDIT_LIMIT, "max": MAX_AUDIT_LIMIT},
        "frames": "top document, same-origin iframes and open shadow roots; cross-origin iframes with crossOriginFrames:true, otherwise listed as uncovered",
        "fingerprint": "hash of ruleId + canonical locator (role+name or verified selector, frame context) + viewport profile; refs are never part of it",
        "readOnly": true,
        "conformance": "partial automated checks; WCAG conformance needs manual review",
    })
}

/// `audit` parameters.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuditQuery {
    #[serde(default)]
    pub space: String,
    /// Subset of [`AUDIT_RULES`] ids; all when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<String>>,
    /// Audit only inside one element (resolved to a single visible match).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Locator>,
    /// Findings listed (the summary always counts every result).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Also list `pass` results (counted either way).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_passes: bool,
    /// Run the probe inside cross-origin iframes too (otherwise they are uncovered).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cross_origin_frames: bool,
    /// Spec 043 R06 (043-C): fail with `EXPECT_FAILED` when a selected rule fails.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub assert: bool,
    /// Plan steps only: store the result under this variable.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}

impl AuditQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.space.is_empty() {
            return Err(CommandError::invalid_argument("space is required"));
        }
        self.selected_rules()?;
        let limit = self.limit();
        if !(1..=MAX_AUDIT_LIMIT).contains(&limit) {
            return Err(CommandError::invalid_argument(format!(
                "audit limit must be 1..={MAX_AUDIT_LIMIT}"
            )));
        }
        if let Some(scope) = &self.scope {
            scope.validate()?;
        }
        Ok(())
    }
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_AUDIT_LIMIT)
    }
    /// The rules that run, in inventory order.
    pub fn selected_rules(&self) -> Result<Vec<&'static str>, CommandError> {
        let Some(wanted) = &self.rules else {
            return Ok(AUDIT_RULES.iter().map(|rule| rule.id).collect());
        };
        if wanted.is_empty() {
            return Err(CommandError::invalid_argument(
                "audit rules must name at least one rule",
            ));
        }
        for id in wanted {
            if audit_rule(id).is_none() {
                return Err(CommandError::invalid_argument(format!(
                    "unknown audit rule {id:?}; expected one of {}",
                    AUDIT_RULES.map(|rule| rule.id).join(", ")
                )));
            }
        }
        Ok(AUDIT_RULES
            .iter()
            .map(|rule| rule.id)
            .filter(|id| wanted.iter().any(|w| w == id))
            .collect())
    }
}

/// The viewport a result was measured in. Part of the fingerprint: the same defect at
/// another size is another finding.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportProfile {
    pub width: u32,
    pub height: u32,
    pub dpr: f64,
    pub touch: bool,
}
impl ViewportProfile {
    fn canonical(&self) -> String {
        format!(
            "{}x{}@{}{}",
            self.width,
            self.height,
            (self.dpr * 100.0).round() / 100.0,
            if self.touch { "+touch" } else { "" }
        )
    }
}

/// A stable way back to the element. Persistent identity is `role`+`name` (when unique) or
/// a verified selector, with the frame (and open shadow host) context; the current `ref`
/// only accompanies it and is never part of the fingerprint.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingLocator {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// Selector checked to match exactly one element when it was taken.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub verified: bool,
    /// Same-origin iframe chain, or `f<n>` for a cross-origin frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    /// Open shadow host path when the element lives in a shadow root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_host: Option<String>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}
impl FindingLocator {
    /// The identity that goes into the fingerprint (no ref).
    pub fn canonical(&self) -> String {
        let mut parts = Vec::new();
        if let Some(frame) = &self.frame {
            parts.push(format!("frame={frame}"));
        }
        if let Some(host) = &self.shadow_host {
            parts.push(format!("shadow={host}"));
        }
        match (&self.role, &self.name, &self.text, &self.selector) {
            (Some(role), Some(name), _, _) => parts.push(format!("role={role};name={name}")),
            (_, _, Some(text), _) => parts.push(format!("text={text}")),
            (_, _, _, Some(selector)) => parts.push(format!("selector={selector}")),
            _ => {
                if let Some(reference) = &self.reference {
                    // Only an ephemeral ref: still an identity for this navigation.
                    parts.push(format!("ref={reference}"));
                }
            }
        }
        parts.join("|")
    }
    /// The locator to re-find the element with `find`/`canopy` (no ref).
    pub fn persistent(&self) -> bool {
        (self.role.is_some() && self.name.is_some())
            || self.text.is_some()
            || self.selector.is_some()
    }
}

/// One structured audit result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditFinding {
    pub finding_id: String,
    pub fingerprint: String,
    pub rule_id: String,
    pub space_id: String,
    pub viewport: ViewportProfile,
    pub status: String,
    pub severity: String,
    pub locator: FindingLocator,
    /// The other element of a pairwise check (the `from` side of an alignment).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related: Option<FindingLocator>,
    pub summary: String,
    pub reason: String,
    pub observed: Value,
    pub expected: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// `full` when the rule decided from computed values, `partial` otherwise.
    pub coverage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<String>,
}

/// Stable 128-bit FNV-1a fingerprint as 32 hex digits (identity, not a security hash).
pub fn finding_fingerprint(
    rule_id: &str,
    locator: &FindingLocator,
    related: Option<&FindingLocator>,
    viewport: &ViewportProfile,
) -> String {
    let mut material = format!(
        "{rule_id}\n{}\n{}",
        locator.canonical(),
        viewport.canonical()
    );
    if let Some(related) = related {
        material.push('\n');
        material.push_str(&related.canonical());
    }
    let hash = |seed: u64| {
        let mut h = seed;
        for byte in material.bytes() {
            h ^= byte as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    };
    format!(
        "{:016x}{:016x}",
        hash(0xcbf2_9ce4_8422_2325),
        hash(0x6c62_272e_07bb_0142)
    )
}

/// Builds a finding with its fingerprint and id.
#[allow(clippy::too_many_arguments)]
pub fn new_finding(
    rule_id: &str,
    space_id: &str,
    viewport: ViewportProfile,
    status: &str,
    locator: FindingLocator,
    related: Option<FindingLocator>,
    summary: String,
    reason: String,
    observed: Value,
    expected: Value,
    units: Option<&str>,
    tolerance: Option<f64>,
) -> AuditFinding {
    let fingerprint = finding_fingerprint(rule_id, &locator, related.as_ref(), &viewport);
    let severity = match audit_rule(rule_id) {
        Some(rule) => rule.severity,
        None if rule_id.starts_with("align.") => "moderate",
        None => "minor",
    };
    AuditFinding {
        finding_id: format!("{rule_id}:{}", &fingerprint[..12]),
        fingerprint,
        rule_id: rule_id.to_string(),
        space_id: space_id.to_string(),
        viewport,
        status: status.to_string(),
        severity: severity.to_string(),
        locator,
        related,
        summary,
        reason,
        observed,
        expected,
        units: units.map(str::to_string),
        tolerance,
        coverage: if matches!(status, "pass" | "fail") {
            "full".into()
        } else {
            "partial".into()
        },
        artifact: None,
    }
}

// ---------------------------------------------------------------------------------------
// Contrast (WCAG 2.2 SC 1.4.3)
// ---------------------------------------------------------------------------------------

/// Relative luminance of an sRGB color (0..=255 channels), linearized as in WCAG.
pub fn relative_luminance(rgb: [f64; 3]) -> f64 {
    let channel = |c: f64| {
        let c = (c / 255.0).clamp(0.0, 1.0);
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// `(L_light + 0.05) / (L_dark + 0.05)`; order-independent, 1..=21.
pub fn contrast_ratio(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn is_large_text(font_px: f64, weight: f64) -> bool {
    font_px >= LARGE_TEXT_PX || (font_px >= LARGE_BOLD_TEXT_PX && weight >= 700.0)
}

pub fn contrast_threshold(font_px: f64, weight: f64) -> f64 {
    if is_large_text(font_px, weight) {
        CONTRAST_LARGE_MIN
    } else {
        CONTRAST_NORMAL_MIN
    }
}

/// Background of a text element as the probe saw it walking up the DOM.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundObservation {
    /// Background colors from the element upwards, up to the first opaque one.
    #[serde(default)]
    pub layers: Vec<Vec<f64>>,
    /// `opaque` (the last layer is opaque), `canvas` (reached the root), `unresolved`.
    #[serde(default)]
    pub base: String,
    /// Reached the root under a dark `color-scheme` (UA-defined canvas color).
    #[serde(default)]
    pub canvas_dark: bool,
    /// What made the background not computable: `gradient`, `image`, `opacity`, `blend`,
    /// `filter`, `unparsed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complex: Option<String>,
}

/// Outcome of the contrast decision for one text element.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastOutcome {
    pub status: &'static str,
    pub reason: String,
    pub ratio: Option<f64>,
    pub threshold: f64,
    pub text: Option<String>,
    pub background: Option<String>,
}

fn rgba(values: &[f64]) -> Option<CanopyRgba> {
    CanopyRgba::from_array(values)
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Decide the contrast of one text element: `pass`/`fail` only from resolved solid
/// colors; anything else is `review` (or `unsupported` for an unreadable text color).
pub fn classify_contrast(
    color: Option<&[f64]>,
    background: &BackgroundObservation,
    font_px: f64,
    weight: f64,
) -> ContrastOutcome {
    let threshold = contrast_threshold(font_px, weight);
    let outcome = |status, reason: &str| ContrastOutcome {
        status,
        reason: reason.to_string(),
        ratio: None,
        threshold,
        text: None,
        background: None,
    };
    let Some(text) = color.and_then(rgba) else {
        return outcome(
            "unsupported",
            "the computed text color is not an sRGB value the audit can read",
        );
    };
    if let Some(complex) = &background.complex {
        let reason = match complex.as_str() {
            "gradient" => "background is a gradient: contrast varies along it, check manually",
            "image" => "background is an image: contrast depends on its pixels, check manually",
            "opacity" => "an ancestor has opacity < 1: the painted colors are not resolved",
            "blend" => "a blend mode mixes the text with what is behind it",
            "filter" => "a CSS filter changes the painted colors",
            _ => "the background color could not be read",
        };
        return outcome("review", reason);
    }
    let mut layers = Vec::new();
    for layer in &background.layers {
        match rgba(layer) {
            Some(color) => layers.push(color),
            None => return outcome("review", "a background color could not be read"),
        }
    }
    let mut painted = match background.base.as_str() {
        "opaque" => match layers.pop() {
            Some(top) if top.a >= 1.0 => top,
            _ => return outcome("review", "the background stack has no opaque layer"),
        },
        "canvas" if !background.canvas_dark => CanopyRgba {
            r: 255.0,
            g: 255.0,
            b: 255.0,
            a: 1.0,
        },
        "canvas" => {
            return outcome(
                "review",
                "transparent backgrounds over a dark color-scheme canvas (UA-defined color)",
            );
        }
        _ => {
            return outcome(
                "review",
                "transparency could not be resolved to a solid color",
            );
        }
    };
    // Layers are listed from the element upwards: composite from the outermost one in.
    for layer in layers.into_iter().rev() {
        painted = layer.over(painted);
    }
    let text = if text.a < 1.0 {
        text.over(painted)
    } else {
        text
    };
    if text.a <= 0.0 {
        return outcome("review", "transparent text");
    }
    let ratio = contrast_ratio([text.r, text.g, text.b], [painted.r, painted.g, painted.b]);
    let pass = ratio >= threshold;
    ContrastOutcome {
        status: if pass { "pass" } else { "fail" },
        reason: if pass {
            format!("contrast {:.2}:1 meets {threshold}:1", round2(ratio))
        } else {
            format!("contrast {:.2}:1 is below {threshold}:1", round2(ratio))
        },
        ratio: Some(ratio),
        threshold,
        text: Some(text.hex()),
        background: Some(painted.hex()),
    }
}

// ---------------------------------------------------------------------------------------
// Probe observation → findings
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AuditRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One element the probe reported, with the facts its `kind` needs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditElement {
    /// `interactive`, `image`, `control`, `orphanLabel`, `overflow`, `text`.
    pub kind: String,
    #[serde(rename = "ref", default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub role: String,
    /// Accessible name as computed by the probe (empty = none).
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_source: Option<String>,
    /// No other element with this role and name in the document.
    #[serde(default)]
    pub role_name_unique: bool,
    #[serde(default)]
    pub selector: Option<String>,
    #[serde(default)]
    pub selector_unique: bool,
    #[serde(default)]
    pub frame: Option<String>,
    #[serde(default)]
    pub shadow_host: Option<String>,
    // image
    /// `alt` attribute: `None` = absent.
    #[serde(default)]
    pub alt: Option<String>,
    #[serde(default)]
    pub decorative: bool,
    // control
    #[serde(default)]
    pub label_sources: Vec<String>,
    #[serde(default)]
    pub placeholder: bool,
    #[serde(default)]
    pub broken_labelledby: bool,
    /// `<label for>` target id (orphan labels).
    #[serde(default)]
    pub for_id: Option<String>,
    // overflow
    #[serde(default)]
    pub rect: AuditRect,
    /// `none` or `root` (cut by `overflow-x` on html/body).
    #[serde(default)]
    pub clip: Option<String>,
    // text
    #[serde(default)]
    pub color: Option<Vec<f64>>,
    #[serde(default)]
    pub background: Option<BackgroundObservation>,
    #[serde(default)]
    pub font_px: f64,
    #[serde(default)]
    pub font_weight: f64,
    #[serde(default)]
    pub sample: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditDocument {
    pub scroll_width: f64,
    pub client_width: f64,
    #[serde(default)]
    pub root_overflow_x: Option<String>,
}

/// A frame the audit did not (or could not) look into.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditFrameNote {
    #[serde(default)]
    pub selector: Option<String>,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub frame_id: Option<String>,
    #[serde(default)]
    pub reason: String,
}

/// What the probe saw in one document (top or one cross-origin frame).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditObservation {
    #[serde(default)]
    pub document: Option<AuditDocument>,
    #[serde(default)]
    pub viewport_width: f64,
    #[serde(default)]
    pub elements: Vec<AuditElement>,
    #[serde(default)]
    pub cross_origin_frames: Vec<AuditFrameNote>,
    #[serde(default)]
    pub same_origin_frames: u32,
    #[serde(default)]
    pub shadow_roots: u32,
    #[serde(default)]
    pub scanned: u32,
    #[serde(default)]
    pub scan_truncated: bool,
}

/// Locator of a probe element: role+name for named widgets (when unique), else the
/// verified selector; frame and shadow context always kept; the ref only accompanies.
pub fn element_locator(element: &AuditElement) -> FindingLocator {
    let by_name = matches!(element.kind.as_str(), "interactive" | "image" | "control")
        && !element.role.is_empty()
        && !element.name.trim().is_empty()
        && element.role_name_unique;
    let mut locator = FindingLocator {
        frame: element.frame.clone(),
        shadow_host: element.shadow_host.clone(),
        reference: element.reference.clone(),
        ..Default::default()
    };
    if by_name {
        locator.role = Some(element.role.clone());
        locator.name = Some(normalize_text(&element.name));
    } else {
        locator.selector = element.selector.clone();
        locator.verified = element.selector_unique;
    }
    locator
}

fn sample(text: &Option<String>) -> Value {
    match text {
        Some(text) => {
            let text = normalize_text(text);
            if text.chars().count() > AUDIT_SAMPLE_CHARS {
                json!(format!(
                    "{}…",
                    text.chars().take(AUDIT_SAMPLE_CHARS).collect::<String>()
                ))
            } else {
                json!(text)
            }
        }
        None => Value::Null,
    }
}

/// Everything needed to turn observations into findings.
#[derive(Debug, Clone)]
pub struct AuditContext<'a> {
    pub space: &'a str,
    pub viewport: ViewportProfile,
    pub rules: Vec<&'static str>,
    /// Scoped audits skip `overflow.document` (it is about the whole page).
    pub scoped: bool,
}

/// Rule results of one observation, in probe order.
pub fn evaluate_observation(
    observation: &AuditObservation,
    context: &AuditContext<'_>,
    top_level: bool,
) -> Vec<AuditFinding> {
    let runs = |id: &str| context.rules.contains(&id);
    let mut findings = Vec::new();
    let mut push = |rule: &str,
                    status: &str,
                    locator: FindingLocator,
                    summary: String,
                    reason: String,
                    observed: Value,
                    expected: Value,
                    units: Option<&str>,
                    tolerance: Option<f64>| {
        findings.push(new_finding(
            rule,
            context.space,
            context.viewport,
            status,
            locator,
            None,
            summary,
            reason,
            observed,
            expected,
            units,
            tolerance,
        ));
    };
    let document_overflows = observation.document.as_ref().is_some_and(|document| {
        document.scroll_width > document.client_width + OVERFLOW_TOLERANCE_PX
    });
    if top_level
        && !context.scoped
        && runs("overflow.document")
        && let Some(document) = &observation.document
    {
        let status = if document_overflows { "fail" } else { "pass" };
        push(
            "overflow.document",
            status,
            FindingLocator {
                selector: Some("html".into()),
                verified: true,
                ..Default::default()
            },
            if document_overflows {
                format!(
                    "document is {} px wide in a {} px viewport",
                    document.scroll_width, document.client_width
                )
            } else {
                "document fits the viewport width".into()
            },
            if document_overflows {
                "the page scrolls horizontally (reflow)".into()
            } else {
                "scrollWidth ≤ clientWidth".into()
            },
            json!({"scrollWidth": document.scroll_width}),
            json!({"maxScrollWidth": document.client_width}),
            Some("px"),
            Some(OVERFLOW_TOLERANCE_PX),
        );
    }
    for element in &observation.elements {
        let locator = element_locator(element);
        let label = if element.name.trim().is_empty() {
            format!("<{}>", element.tag)
        } else {
            format!("{} \"{}\"", element.role, normalize_text(&element.name))
        };
        match element.kind.as_str() {
            "interactive" if runs("name.interactive") => {
                let named = !element.name.trim().is_empty();
                push(
                    "name.interactive",
                    if named { "pass" } else { "fail" },
                    locator,
                    if named {
                        format!("{label} has an accessible name")
                    } else {
                        format!("{} <{}> has no accessible name", element.role, element.tag)
                    },
                    if named {
                        format!(
                            "named by {}",
                            element.name_source.as_deref().unwrap_or("content")
                        )
                    } else {
                        "no aria-label, aria-labelledby, text content, alt or title".into()
                    },
                    json!({"name": normalize_text(&element.name), "role": element.role}),
                    json!({"name": "non-empty"}),
                    None,
                    None,
                );
            }
            "image" if runs("img.alt") => {
                let (status, reason) = if element.decorative {
                    (
                        "pass",
                        "decorative (alt=\"\", role=presentation/none or aria-hidden)",
                    )
                } else if !element.name.trim().is_empty() {
                    ("pass", "informative image with a text alternative")
                } else if element.alt.is_some() {
                    // alt present but only whitespace: treated as empty = decorative.
                    ("pass", "decorative (empty alt)")
                } else {
                    ("fail", "no alt attribute, aria-label or aria-labelledby")
                };
                push(
                    "img.alt",
                    status,
                    locator,
                    if status == "fail" {
                        "image without a text alternative".into()
                    } else {
                        format!("{label}: {reason}")
                    },
                    reason.into(),
                    json!({"alt": element.alt, "decorative": element.decorative}),
                    json!({"alt": "present (empty when decorative)"}),
                    None,
                    None,
                );
            }
            "control" if runs("form.label") => {
                let labelled = !element.label_sources.is_empty() && !element.broken_labelledby;
                let (status, reason) = if element.broken_labelledby {
                    ("fail", "aria-labelledby points to ids that do not exist")
                } else if labelled {
                    ("pass", "labelled")
                } else if element.placeholder {
                    (
                        "fail",
                        "placeholder only: it disappears while typing and is not a label",
                    )
                } else {
                    (
                        "fail",
                        "no label element, aria-label, aria-labelledby or title",
                    )
                };
                push(
                    "form.label",
                    status,
                    locator,
                    if status == "pass" {
                        format!(
                            "{label} is labelled by {}",
                            element.label_sources.join(", ")
                        )
                    } else {
                        format!("{} <{}> has no usable label", element.role, element.tag)
                    },
                    reason.into(),
                    json!({"labelSources": element.label_sources, "placeholder": element.placeholder}),
                    json!({"label": "label, aria-label, aria-labelledby or title"}),
                    None,
                    None,
                );
            }
            "orphanLabel" if runs("form.label") => {
                push(
                    "form.label",
                    "fail",
                    locator,
                    format!(
                        "<label for=\"{}\"> has no matching field",
                        element.for_id.as_deref().unwrap_or("")
                    ),
                    "the label is not associated with any form field".into(),
                    json!({"for": element.for_id}),
                    json!({"for": "id of an existing field"}),
                    None,
                    None,
                );
            }
            "overflow" if runs("overflow.element") => {
                let width = observation.viewport_width;
                let right = element.rect.x + element.rect.width;
                let past = (right - width).max(-element.rect.x).max(0.0);
                let clipped = element.clip.as_deref() == Some("root");
                let status = if top_level && document_overflows && !clipped {
                    "fail"
                } else {
                    "review"
                };
                push(
                    "overflow.element",
                    status,
                    locator,
                    format!(
                        "<{}> extends {} px past the viewport",
                        element.tag,
                        round2(past)
                    ),
                    if status == "fail" {
                        "the element makes the page scroll sideways".into()
                    } else if clipped {
                        "content past the viewport is cut by overflow-x on the root".into()
                    } else {
                        "the element extends past the viewport but the page does not scroll; check it is intended".into()
                    },
                    json!({"left": round2(element.rect.x), "right": round2(right)}),
                    json!({"left": 0, "right": width}),
                    Some("px"),
                    Some(OVERFLOW_TOLERANCE_PX),
                );
            }
            "text" if runs("contrast.text") => {
                let background = element.background.clone().unwrap_or_default();
                let outcome = classify_contrast(
                    element.color.as_deref(),
                    &background,
                    element.font_px,
                    element.font_weight,
                );
                push(
                    "contrast.text",
                    outcome.status,
                    locator,
                    match outcome.ratio {
                        Some(ratio) => format!(
                            "text contrast {:.2}:1 ({} px, weight {})",
                            round2(ratio),
                            element.font_px,
                            element.font_weight
                        ),
                        None => format!("text contrast not computable: {}", outcome.reason),
                    },
                    outcome.reason.clone(),
                    json!({
                        "ratio": outcome.ratio.map(round2),
                        "text": outcome.text,
                        "background": outcome.background,
                        "fontPx": element.font_px,
                        "fontWeight": element.font_weight,
                        "large": is_large_text(element.font_px, element.font_weight),
                        "sample": sample(&element.sample),
                    }),
                    json!({"minRatio": outcome.threshold}),
                    Some("ratio"),
                    None,
                );
            }
            _ => {}
        }
    }
    findings
}

/// Make `findingId`s unique inside one report (two elements with the same canonical
/// locator get `#2`, `#3`… in document order; the fingerprint stays the same).
pub fn dedupe_finding_ids(findings: &mut [AuditFinding]) {
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for finding in findings.iter_mut() {
        let count = seen.entry(finding.finding_id.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            finding.finding_id = format!("{}#{}", finding.finding_id, count);
        }
    }
}

/// The `audit` result: summary over every result, the bounded list (non-pass first in
/// document order, passes only with `includePasses`) and coverage notes.
pub fn build_audit_report(
    mut findings: Vec<AuditFinding>,
    query: &AuditQuery,
    context: &AuditContext<'_>,
    coverage: Value,
) -> Value {
    dedupe_finding_ids(&mut findings);
    let mut summary: BTreeMap<&str, u32> =
        [("pass", 0), ("fail", 0), ("review", 0), ("unsupported", 0)].into();
    let mut by_rule: BTreeMap<String, BTreeMap<&str, u32>> = BTreeMap::new();
    for rule in &context.rules {
        by_rule.insert(
            (*rule).to_string(),
            [("pass", 0), ("fail", 0), ("review", 0), ("unsupported", 0)].into(),
        );
    }
    for finding in &findings {
        for counts in [
            &mut summary,
            by_rule.entry(finding.rule_id.clone()).or_default(),
        ] {
            if let Some(count) = counts.get_mut(finding.status.as_str()) {
                *count += 1;
            }
        }
    }
    let rank = |status: &str| match status {
        "fail" => 0,
        "review" => 1,
        "unsupported" => 2,
        _ => 3,
    };
    let eligible: Vec<&AuditFinding> = {
        let mut list: Vec<&AuditFinding> = findings
            .iter()
            .filter(|finding| query.include_passes || finding.status != "pass")
            .collect();
        list.sort_by_key(|finding| rank(&finding.status));
        list
    };
    let listed: Vec<&AuditFinding> = eligible
        .iter()
        .take(query.limit() as usize)
        .copied()
        .collect();
    let total: u32 = summary.values().sum();
    let mut summary_value: Map<String, Value> = summary
        .iter()
        .map(|(k, v)| ((*k).to_string(), json!(v)))
        .collect();
    summary_value.insert("total".into(), json!(total));
    // Spec 043 R06 (043-C): every non-pass finding carries its re-runnable check.
    let listed_values: Vec<Value> = listed
        .iter()
        .map(|finding| {
            let mut value = json!(finding);
            if finding.status != "pass"
                && let Some(check) = finding_check(finding)
            {
                value["check"] = check;
            }
            value
        })
        .collect();
    json!({
        "space": context.space,
        "viewport": context.viewport,
        "rules": context.rules,
        "summary": summary_value,
        "byRule": by_rule,
        "findings": listed_values,
        "listed": listed.len(),
        "eligible": eligible.len(),
        "truncated": eligible.len() > listed.len(),
        "coverage": coverage,
        "conformance": "partial automated checks; WCAG conformance needs manual review",
    })
}

/// Coverage notes of a run: frames seen, uncovered cross-origin frames, scan bounds.
pub fn audit_coverage(
    observation: &AuditObservation,
    probed_cross_origin: u32,
    uncovered: &[AuditFrameNote],
    scoped: bool,
    rules: &[&str],
) -> Value {
    let mut notes = Vec::new();
    if !uncovered.is_empty() {
        notes.push(json!(format!(
            "{} cross-origin frame(s) not audited; pass crossOriginFrames:true",
            uncovered.len()
        )));
    }
    if scoped && rules.contains(&"overflow.document") {
        notes.push(json!("scoped audit: overflow.document not evaluated"));
    }
    if observation.scan_truncated {
        notes.push(json!(format!(
            "scan stopped after {AUDIT_SCAN_CAP} elements per document"
        )));
    }
    notes.push(json!(
        "closed shadow roots, canvas/SVG text and positioned overlap are not covered"
    ));
    json!({
        "partial": !uncovered.is_empty() || observation.scan_truncated,
        "scope": if scoped { "element" } else { "document" },
        "scanned": observation.scanned,
        "scanTruncated": observation.scan_truncated,
        "frames": {
            "sameOrigin": observation.same_origin_frames,
            "crossOriginAudited": probed_cross_origin,
            "uncovered": uncovered,
        },
        "openShadowRoots": observation.shadow_roots,
        "notes": notes,
    })
}

// ---------------------------------------------------------------------------------------
// R06: alignment findings and the re-runnable check
// ---------------------------------------------------------------------------------------

/// Locator of one `canopy align` side, persistent unless it was a ref.
pub fn point_locator(point: &CanopyPoint) -> FindingLocator {
    FindingLocator {
        role: point.role.clone(),
        name: point.name.clone().filter(|_| point.role.is_some()),
        text: point.text.clone(),
        selector: point.selector.clone(),
        reference: point.reference.clone(),
        ..Default::default()
    }
}

/// R06: a `canopy align` with a `tolerance` as a finding (`pass`/`fail`) with the
/// worst delta in CSS px, and the typed check that reproduces it (`assert:true`) when both
/// sides have persistent locators.
pub fn align_finding(
    space: &str,
    viewport: ViewportProfile,
    query: &CanopyQuery,
    align: &Value,
) -> Option<(AuditFinding, Option<Value>)> {
    let tolerance = query.tolerance?;
    let (from, to) = (query.from.as_ref()?, query.to.as_ref()?);
    let summary = &align["summary"];
    let max_abs = summary["maxAbsDelta"].as_f64()?;
    let pass = summary["allWithinTolerance"].as_bool().unwrap_or(false);
    let axis = align["axis"].as_str().unwrap_or("x");
    let mode = align["mode"].as_str().unwrap_or("center");
    let rule = format!("align.{axis}.{mode}");
    let (locator, related) = (point_locator(to), point_locator(from));
    let finding = new_finding(
        &rule,
        space,
        viewport,
        if pass { "pass" } else { "fail" },
        locator.clone(),
        Some(related.clone()),
        format!(
            "{} of {} pair(s) aligned on {axis} ({mode}); worst |Δ| {max_abs} px",
            summary["withinTolerance"].as_u64().unwrap_or(0),
            summary["pairs"].as_u64().unwrap_or(0)
        ),
        if pass {
            format!("every |Δ| ≤ {tolerance} px")
        } else {
            format!("|Δ| {max_abs} px exceeds the tolerance of {tolerance} px")
        },
        json!({"maxAbsDelta": max_abs, "meanDelta": summary["meanDelta"]}),
        json!({"maxAbsDelta": tolerance}),
        Some("px"),
        Some(tolerance),
    );
    let check = (locator.persistent() && related.persistent()).then(|| {
        let side = |point: &CanopyPoint| {
            let mut side = point.clone();
            side.reference = None;
            side.revision = None;
            serde_json::to_value(side).unwrap_or(Value::Null)
        };
        json!({
            "op": "canopy",
            "action": "align",
            "from": side(from),
            "to": side(to),
            "axis": axis,
            "mode": mode,
            "tolerance": tolerance,
            "assert": true,
        })
    });
    Some((finding, check))
}

/// `canopy align` with `assert:true`: out-of-tolerance pairs fail with `EXPECT_FAILED`
/// (a missing side stays `NO_MATCH`, raised before).
pub fn align_assertion(align: &Value) -> Result<(), CommandError> {
    let summary = &align["summary"];
    if summary["allWithinTolerance"].as_bool() == Some(true) {
        return Ok(());
    }
    let tolerance = summary["tolerance"].as_f64().unwrap_or(0.0);
    let off: Vec<Value> = align["pairs"]
        .as_array()
        .map(|pairs| {
            pairs
                .iter()
                .filter(|pair| {
                    pair["delta"]
                        .as_f64()
                        .is_some_and(|d| d.abs() > tolerance + 1e-9)
                })
                .take(EXPECT_MAX_CANDIDATES)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Err(CommandError::new(
        "EXPECT_FAILED",
        format!(
            "alignment on {} ({}) is off by {} px (tolerance {tolerance} px)",
            align["axis"].as_str().unwrap_or("?"),
            align["mode"].as_str().unwrap_or("?"),
            summary["maxAbsDelta"]
        ),
    )
    .with_details(json!({
        "reason": "misaligned",
        "expected": {"maxAbsDelta": tolerance},
        "actual": {"maxAbsDelta": summary["maxAbsDelta"], "withinTolerance": summary["withinTolerance"], "pairs": summary["pairs"]},
        "outOfTolerance": off,
        "units": "px",
    })))
}

// ---------------------------------------------------------------------------------------
// R06 (043-C): audit findings as typed, re-runnable checks
// ---------------------------------------------------------------------------------------

/// Rules measured on the whole document: their check takes no `scope`.
const DOCUMENT_RULES: [&str; 1] = ["overflow.document"];

/// The `scope` locator that finds a finding's element again: role+name when unique, else
/// the verified selector. `None` inside an iframe or a shadow root (a scope resolves in
/// the top document only) or with an ephemeral ref.
pub fn finding_scope(locator: &FindingLocator) -> Option<Locator> {
    if locator.frame.is_some() || locator.shadow_host.is_some() || !locator.persistent() {
        return None;
    }
    if let Some(role) = &locator.role {
        return Some(Locator {
            role: Some(role.clone()),
            name: locator.name.clone(),
            ..Default::default()
        });
    }
    locator.selector.as_ref().map(|selector| Locator {
        selector: Some(selector.clone()),
        ..Default::default()
    })
}

/// R06: the typed check that reproduces an audit finding: an `audit` plan step (also a
/// valid `audit` command with the space added) limited to its rule and element, with
/// `assert:true`. It fails while the defect is there and passes once it is fixed; a
/// vanished element is `ELEMENT_NOT_FOUND`, not a pass. `None` for alignment findings
/// (they carry their own `canopy align` check) and for elements no scope can name.
pub fn finding_check(finding: &AuditFinding) -> Option<Value> {
    audit_rule(&finding.rule_id)?;
    if DOCUMENT_RULES.contains(&finding.rule_id.as_str()) {
        return Some(json!({"op": "audit", "rules": [finding.rule_id], "assert": true}));
    }
    let scope = finding_scope(&finding.locator)?;
    Some(json!({"op": "audit", "rules": [finding.rule_id], "scope": scope, "assert": true}))
}

/// `audit` with `assert:true`: any `fail` result is `EXPECT_FAILED` (`reason:"auditFailed"`)
/// with the counts and the first failing findings; `review`/`unsupported` never fail it.
pub fn audit_assertion(report: &Value) -> Result<(), CommandError> {
    let failed = report["summary"]["fail"].as_u64().unwrap_or(0);
    if failed == 0 {
        return Ok(());
    }
    let failing: Vec<Value> = report["findings"]
        .as_array()
        .map(|findings| {
            findings
                .iter()
                .filter(|finding| finding["status"] == "fail")
                .take(EXPECT_MAX_CANDIDATES)
                .map(|finding| {
                    json!({
                        "findingId": finding["findingId"], "ruleId": finding["ruleId"],
                        "locator": finding["locator"], "summary": finding["summary"],
                        "observed": finding["observed"], "expected": finding["expected"],
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Err(CommandError::new(
        "EXPECT_FAILED",
        format!(
            "audit found {failed} failing result(s) for {}",
            report["rules"]
                .as_array()
                .map(|rules| rules
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "))
                .unwrap_or_default()
        ),
    )
    .with_details(json!({
        "reason": "auditFailed",
        "expected": {"fail": 0},
        "actual": report["summary"],
        "failing": failing,
    })))
}

/// Computed values compare after trimming and collapsing whitespace.
fn style_value_matches(actual: &Value, expected: &str) -> bool {
    let normalize = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    actual
        .as_str()
        .is_some_and(|actual| normalize(actual) == normalize(expected))
}

/// R06 (043-C): `canopy style` with `expect`: every match must have every expected value.
/// No match is `NO_MATCH` (a missing element is not a style defect); a different value is
/// `EXPECT_FAILED` with `reason:"styleMismatch"` and the values each match has.
pub fn style_assertion(
    expected: &std::collections::BTreeMap<String, String>,
    result: &Value,
) -> Result<(), CommandError> {
    let matches = result["matches"].as_array().cloned().unwrap_or_default();
    if matches.is_empty() {
        return Err(CommandError::new(
            "NO_MATCH",
            "style expect: no element matched the locator",
        ));
    }
    let mut off = Vec::new();
    for item in &matches {
        let values = &item["values"];
        let differing: Map<String, Value> = expected
            .iter()
            .filter(|(name, value)| !style_value_matches(&values[name.as_str()], value))
            .map(|(name, _)| {
                let actual = values.get(name.as_str()).cloned().unwrap_or(Value::Null);
                (name.clone(), actual)
            })
            .collect();
        if !differing.is_empty() {
            off.push(json!({
                "ref": item["ref"], "selector": item["selector"], "actual": differing,
                "values": values,
            }));
        }
    }
    if off.is_empty() {
        return Ok(());
    }
    let fields: Vec<String> = off[0]["actual"]
        .as_object()
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();
    Err(CommandError::new(
        "EXPECT_FAILED",
        format!(
            "{} of {} match(es) differ in {}",
            off.len(),
            matches.len(),
            fields.join(", ")
        ),
    )
    .with_details(json!({
        "reason": "styleMismatch",
        "expected": expected,
        "actual": off.first().map(|entry| entry["actual"].clone()),
        "mismatches": off.into_iter().take(EXPECT_MAX_CANDIDATES).collect::<Vec<_>>(),
    })))
}

/// R06 (043-C): the re-runnable check of a `canopy style` read: the same read with the
/// values it found as `expect`. Only for one match, explicit `properties` and a persistent
/// locator (never a ref); values a shorthand could not fold are left out.
pub fn style_check(query: &CanopyQuery, result: &Value) -> Option<Value> {
    if query.reference.is_some() || query.properties.is_none() {
        return None;
    }
    let matches = result["matches"].as_array()?;
    if matches.len() != 1 || result["total"].as_u64() != Some(1) {
        return None;
    }
    let values = matches[0]["values"].as_object()?;
    let expect: Map<String, Value> = query
        .properties
        .as_ref()?
        .iter()
        .filter_map(|name| {
            values
                .get(name)
                .and_then(Value::as_str)
                .map(|value| (name.clone(), json!(value)))
        })
        .collect();
    if expect.is_empty() {
        return None;
    }
    let mut check = json!({"op": "canopy", "action": "style"});
    for (key, value) in [
        ("selector", query.selector.clone()),
        ("text", query.text.clone()),
        ("role", query.role.clone()),
        ("name", query.name.clone()),
        ("pseudo", query.pseudo.clone()),
        ("state", query.state.clone()),
    ] {
        if let Some(value) = value {
            check[key] = json!(value);
        }
    }
    check["properties"] = json!(expect.keys().collect::<Vec<_>>());
    check["expect"] = Value::Object(expect);
    Some(check)
}

// ---------------------------------------------------------------------------------------
// R03: side-by-side comparison of one Canopy read across spaces
// ---------------------------------------------------------------------------------------

pub const MIN_COMPARE_SPACES: usize = 2;
pub const MAX_COMPARE_SPACES: usize = 4;

fn brief_match(item: &Value) -> Value {
    json!({
        "ref": item["ref"], "selector": item["selector"], "name": item["name"],
        "rect": item["rect"], "visible": item["visible"],
    })
}

/// Per-space entry of a `style` read: one match = `ok`, none = `notFound`, several =
/// `ambiguous` (with the matches), an error = `error`.
fn style_entry(space: &str, result: &Result<Value, CommandError>) -> Value {
    match result {
        Err(error) => json!({"space": space, "status": "error", "error": error}),
        Ok(value) => {
            let matches = value["matches"].as_array().cloned().unwrap_or_default();
            let total = value["total"].as_u64().unwrap_or(matches.len() as u64);
            match total {
                0 => json!({"space": space, "status": "notFound"}),
                1 => {
                    let item = &matches[0];
                    json!({
                        "space": space, "status": "ok", "ref": item["ref"],
                        "selector": item["selector"], "rect": item["rect"],
                        "visible": item["visible"], "values": item["values"],
                    })
                }
                _ => json!({
                    "space": space, "status": "ambiguous", "total": total,
                    "matches": matches.iter().take(EXPECT_MAX_CANDIDATES).map(brief_match).collect::<Vec<_>>(),
                }),
            }
        }
    }
}

fn align_entry(space: &str, result: &Result<Value, CommandError>) -> Value {
    match result {
        Ok(value) => {
            let align = &value["align"];
            let mut entry = json!({
                "space": space, "status": "ok", "summary": align["summary"],
                "pairing": align["pairing"], "pairs": align["pairs"],
            });
            if let Some(finding) = value.get("finding") {
                entry["finding"] = finding.clone();
            }
            entry
        }
        Err(error) if error.code == "NO_MATCH" => {
            json!({"space": space, "status": "notFound", "reason": error.message})
        }
        Err(error)
            if error.code == "INVALID_ARGUMENT" && error.message.starts_with("align pairs") =>
        {
            json!({"space": space, "status": "ambiguous", "reason": error.message})
        }
        Err(error) => json!({"space": space, "status": "error", "error": error}),
    }
}

/// Values that differ between the comparable (`ok`) spaces, with each space's value.
fn differences(entries: &[Value], fields: &[(&str, Vec<&str>)]) -> (Vec<Value>, Vec<String>) {
    let ok: Vec<&Value> = entries.iter().filter(|e| e["status"] == "ok").collect();
    let mut differs = Vec::new();
    let mut same = Vec::new();
    for (label, path) in fields {
        let mut values = Map::new();
        let mut distinct = BTreeSet::new();
        for entry in &ok {
            let mut value = *entry;
            for key in path {
                value = &value[*key];
            }
            distinct.insert(value.to_string());
            values.insert(
                entry["space"].as_str().unwrap_or("").to_string(),
                value.clone(),
            );
        }
        if distinct.len() > 1 {
            differs.push(json!({"field": label, "values": values}));
        } else if !ok.is_empty() {
            same.push((*label).to_string());
        }
    }
    (differs, same)
}

/// R03: compare one `canopy style`/`align` read run in each space (`results` in the
/// requested order, the base space first).
pub fn compare_canopy(read: &str, results: &[(String, Result<Value, CommandError>)]) -> Value {
    let entries: Vec<Value> = results
        .iter()
        .map(|(space, result)| match read {
            "align" => align_entry(space, result),
            _ => style_entry(space, result),
        })
        .collect();
    let ok = entries.iter().filter(|e| e["status"] == "ok").count();
    let fields: Vec<(String, Vec<String>)> = match read {
        "align" => [
            "maxAbsDelta",
            "meanDelta",
            "minDelta",
            "maxDelta",
            "pairs",
            "allWithinTolerance",
        ]
        .iter()
        .map(|k| {
            (
                format!("summary.{k}"),
                vec!["summary".to_string(), (*k).to_string()],
            )
        })
        .collect(),
        _ => {
            let mut properties = BTreeSet::new();
            for entry in entries.iter().filter(|e| e["status"] == "ok") {
                if let Some(values) = entry["values"].as_object() {
                    properties.extend(values.keys().cloned());
                }
            }
            let mut fields: Vec<(String, Vec<String>)> = ["width", "height"]
                .iter()
                .map(|k| {
                    (
                        format!("box.{k}"),
                        vec!["rect".to_string(), (*k).to_string()],
                    )
                })
                .collect();
            fields.extend(
                properties
                    .into_iter()
                    .map(|p| (p.clone(), vec!["values".to_string(), p])),
            );
            fields
        }
    };
    let borrowed: Vec<(&str, Vec<&str>)> = fields
        .iter()
        .map(|(label, path)| (label.as_str(), path.iter().map(String::as_str).collect()))
        .collect();
    let (differs, same) = differences(&entries, &borrowed);
    json!({
        "read": read,
        "base": results.first().map(|(space, _)| space.clone()),
        "spaces": entries,
        "comparable": ok,
        "differences": differs,
        "same": same,
        "note": if ok < 2 { Value::from("fewer than two spaces resolved to exactly one element; nothing to diff") } else { Value::Null },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> ViewportProfile {
        ViewportProfile {
            width: 390,
            height: 844,
            dpr: 3.0,
            touch: true,
        }
    }

    fn context(rules: Vec<&'static str>) -> AuditContext<'static> {
        AuditContext {
            space: "s1",
            viewport: profile(),
            rules,
            scoped: false,
        }
    }

    fn all_rules() -> Vec<&'static str> {
        AUDIT_RULES.iter().map(|rule| rule.id).collect()
    }

    fn finding_with(rule: &str, status: &str, locator: FindingLocator) -> AuditFinding {
        new_finding(
            rule,
            "s1",
            profile(),
            status,
            locator,
            None,
            "summary".into(),
            "reason".into(),
            json!({}),
            json!({}),
            None,
            None,
        )
    }

    #[test]
    fn spec043_r06_finding_check_scopes_the_rule_to_the_element() {
        let by_role = FindingLocator {
            role: Some("button".into()),
            name: Some("Buy".into()),
            ..Default::default()
        };
        let check = finding_check(&finding_with("contrast.text", "fail", by_role)).unwrap();
        assert_eq!(
            check,
            json!({"op":"audit","rules":["contrast.text"],
                   "scope":{"role":"button","name":"Buy"},"assert":true})
        );
        let by_selector = FindingLocator {
            selector: Some("main > img:nth-of-type(2)".into()),
            verified: true,
            reference: Some("r9".into()),
            ..Default::default()
        };
        let check = finding_check(&finding_with("img.alt", "fail", by_selector)).unwrap();
        assert_eq!(
            check["scope"],
            json!({"selector":"main > img:nth-of-type(2)"})
        );
        // The check is a valid plan step and command (no ref, ever).
        let query: AuditQuery = serde_json::from_value(json!({
            "space":"s1","rules":check["rules"],"scope":check["scope"],"assert":true
        }))
        .unwrap();
        query.validate().unwrap();
        // Document rules take no scope.
        let document = finding_check(&finding_with(
            "overflow.document",
            "fail",
            FindingLocator::default(),
        ))
        .unwrap();
        assert!(document.get("scope").is_none());
    }

    #[test]
    fn spec043_r06_no_check_without_a_reachable_persistent_locator() {
        let ephemeral = FindingLocator {
            reference: Some("r3".into()),
            ..Default::default()
        };
        assert!(finding_check(&finding_with("img.alt", "fail", ephemeral)).is_none());
        let in_frame = FindingLocator {
            selector: Some("img".into()),
            verified: true,
            frame: Some("iframe#ad".into()),
            ..Default::default()
        };
        assert!(finding_check(&finding_with("img.alt", "fail", in_frame)).is_none());
        let in_shadow = FindingLocator {
            role: Some("button".into()),
            name: Some("Go".into()),
            shadow_host: Some("x-card".into()),
            ..Default::default()
        };
        assert!(finding_check(&finding_with("name.interactive", "fail", in_shadow)).is_none());
        let align = FindingLocator {
            selector: Some(".a".into()),
            verified: true,
            ..Default::default()
        };
        assert!(finding_check(&finding_with("align.x.center", "fail", align)).is_none());
    }

    fn style_query(value: Value) -> CanopyQuery {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn spec043_r06_style_check_freezes_the_values_it_read() {
        let query = style_query(json!({"space":"s1","action":"style","selector":".cta",
            "properties":["color","border-radius","margin"]}));
        let result = json!({"total":1,"matches":[{"ref":"r4","selector":".cta","values":{
            "color":"rgb(255, 0, 0)","border-radius":"4px",
            "margin-top":"0px","margin-right":"8px"}}]});
        let check = style_check(&query, &result).unwrap();
        // The non-uniform shorthand (margin) is left out; the check is a valid plan step.
        assert_eq!(
            check,
            json!({"op":"canopy","action":"style","selector":".cta",
                   "properties":["border-radius","color"],
                   "expect":{"border-radius":"4px","color":"rgb(255, 0, 0)"}})
        );
        let step: PlanStep = serde_json::from_value(check.clone()).unwrap();
        step.validate().unwrap();
        // No check for a ref, several matches, or the default property list.
        let by_ref =
            style_query(json!({"space":"s1","action":"style","ref":"r4","properties":["color"]}));
        assert!(style_check(&by_ref, &result).is_none());
        let several = json!({"total":2,"matches":[result["matches"][0].clone(), result["matches"][0].clone()]});
        assert!(style_check(&query, &several).is_none());
        let defaults = style_query(json!({"space":"s1","action":"style","selector":".cta"}));
        assert!(style_check(&defaults, &result).is_none());
    }

    #[test]
    fn spec043_r06_style_assertion_fails_on_a_different_value_and_no_match() {
        let expected: std::collections::BTreeMap<String, String> =
            [("color".to_string(), "rgb(0, 0, 0)".to_string())].into();
        let ok = json!({"total":1,"matches":[{"ref":"r1","values":{"color":"rgb(0,  0, 0) "}}]});
        style_assertion(&expected, &ok).unwrap(); // whitespace is normalized
        let ok = json!({"total":1,"matches":[{"ref":"r1","values":{"color":" rgb(0, 0, 0)"}}]});
        style_assertion(&expected, &ok).unwrap();
        let bad = json!({"total":2,"matches":[
            {"ref":"r1","values":{"color":"rgb(0, 0, 0)"}},
            {"ref":"r2","selector":".b","values":{"color":"rgb(119, 119, 119)"}}]});
        let error = style_assertion(&expected, &bad).unwrap_err();
        assert_eq!(error.code, "EXPECT_FAILED");
        let details = error.details.unwrap();
        assert_eq!(details["reason"], "styleMismatch");
        assert_eq!(details["actual"], json!({"color":"rgb(119, 119, 119)"}));
        assert_eq!(details["mismatches"][0]["ref"], "r2");
        let none = json!({"total":0,"matches":[]});
        assert_eq!(
            style_assertion(&expected, &none).unwrap_err().code,
            "NO_MATCH"
        );
    }

    #[test]
    fn spec043_r06_style_expect_names_the_properties_it_reads() {
        let CanopyRequest::Style { properties, .. } = style_query(
            json!({"space":"s1","action":"style","selector":"a","expect":{"color":"red"}}),
        )
        .parse()
        .unwrap() else {
            panic!("style")
        };
        assert_eq!(properties.requested, vec!["color"]);
        let outside = style_query(json!({"space":"s1","action":"style","selector":"a",
            "properties":["margin"],"expect":{"color":"red"}}));
        assert!(outside.parse().is_err());
        let empty = style_query(json!({"space":"s1","action":"style","selector":"a","expect":{}}));
        assert!(empty.parse().is_err());
        let unknown = style_query(
            json!({"space":"s1","action":"style","selector":"a","expect":{"behavior":"x"}}),
        );
        assert!(unknown.parse().is_err());
        let on_align = style_query(
            json!({"space":"s1","action":"find","selector":"a","expect":{"color":"red"}}),
        );
        assert!(on_align.parse().is_err());
    }

    #[test]
    fn spec043_r06_audit_assertion_fails_only_on_fail_results() {
        let passing = json!({"rules":["img.alt"],"summary":{"pass":3,"fail":0,"review":2,"unsupported":1},"findings":[]});
        audit_assertion(&passing).unwrap();
        let failing = json!({
            "rules":["img.alt","form.label"],
            "summary":{"pass":1,"fail":2,"review":0,"unsupported":0},
            "findings":[
                {"findingId":"img.alt:aaa","ruleId":"img.alt","status":"fail","locator":{"selector":"img"},"summary":"s","observed":{},"expected":{}},
                {"findingId":"form.label:bbb","ruleId":"form.label","status":"review","locator":{},"summary":"s"},
            ]
        });
        let error = audit_assertion(&failing).unwrap_err();
        assert_eq!(error.code, "EXPECT_FAILED");
        let details = error.details.unwrap();
        assert_eq!(details["reason"], "auditFailed");
        assert_eq!(details["expected"], json!({"fail":0}));
        assert_eq!(details["failing"].as_array().unwrap().len(), 1);
        assert!(
            error.message.contains("img.alt, form.label"),
            "{}",
            error.message
        );
    }

    fn solid(rgb: [f64; 3]) -> BackgroundObservation {
        BackgroundObservation {
            layers: vec![vec![rgb[0], rgb[1], rgb[2], 1.0]],
            base: "opaque".into(),
            ..Default::default()
        }
    }

    #[test]
    fn s043_r04_contrast_ratio_matches_wcag_reference_values() {
        // Black on white is 21:1, same colors 1:1, order-independent.
        assert!((contrast_ratio([0.0; 3], [255.0; 3]) - 21.0).abs() < 1e-9);
        assert!((contrast_ratio([255.0; 3], [0.0; 3]) - 21.0).abs() < 1e-9);
        assert!((contrast_ratio([119.0; 3], [119.0; 3]) - 1.0).abs() < 1e-9);
        // #777 on white ≈ 4.48:1 (the classic just-below-AA gray), #767676 ≈ 4.54:1.
        let gray = contrast_ratio([119.0; 3], [255.0; 3]);
        assert!((gray - 4.478).abs() < 0.005, "{gray}");
        let aa = contrast_ratio([118.0; 3], [255.0; 3]);
        assert!((4.5..4.6).contains(&aa), "{aa}");
        // Linearization knee: 0.04045 → c/12.92.
        assert!((relative_luminance([10.0, 10.0, 10.0]) - (10.0 / 255.0 / 12.92)).abs() < 1e-12);
    }

    #[test]
    fn s043_r04_large_text_thresholds() {
        assert_eq!(contrast_threshold(16.0, 400.0), 4.5);
        assert_eq!(contrast_threshold(24.0, 400.0), 3.0);
        assert_eq!(contrast_threshold(23.9, 400.0), 4.5);
        assert_eq!(contrast_threshold(18.66, 700.0), 3.0);
        assert_eq!(contrast_threshold(18.66, 600.0), 4.5);
        assert_eq!(contrast_threshold(18.0, 700.0), 4.5);
    }

    #[test]
    fn s043_r04_contrast_pass_fail_only_from_resolved_solid_colors() {
        let white = [255.0; 3];
        // #777 on white: fails normal text, passes large text.
        let fail = classify_contrast(
            Some(&[119.0, 119.0, 119.0, 1.0]),
            &solid(white),
            16.0,
            400.0,
        );
        assert_eq!(fail.status, "fail");
        assert_eq!(fail.background.as_deref(), Some("#ffffff"));
        let large = classify_contrast(
            Some(&[119.0, 119.0, 119.0, 1.0]),
            &solid(white),
            24.0,
            400.0,
        );
        assert_eq!(large.status, "pass");
        // Translucent layer over an opaque one: composited, then decided.
        let stacked = BackgroundObservation {
            layers: vec![vec![0.0, 0.0, 0.0, 0.5], vec![255.0, 255.0, 255.0, 1.0]],
            base: "opaque".into(),
            ..Default::default()
        };
        let mid = classify_contrast(Some(&[255.0, 255.0, 255.0, 1.0]), &stacked, 16.0, 400.0);
        assert_eq!(mid.background.as_deref(), Some("#808080"));
        assert_eq!(mid.status, "fail");
        // Reaching a light canvas = white.
        let canvas = BackgroundObservation {
            base: "canvas".into(),
            ..Default::default()
        };
        assert_eq!(
            classify_contrast(Some(&[0.0, 0.0, 0.0, 1.0]), &canvas, 16.0, 400.0).status,
            "pass"
        );
        // Translucent text over a resolved background is composited too.
        let faint = classify_contrast(Some(&[0.0, 0.0, 0.0, 0.2]), &solid(white), 16.0, 400.0);
        assert_eq!(faint.status, "fail");
    }

    #[test]
    fn s043_r04_contrast_not_computable_is_review_or_unsupported_never_pass_fail() {
        for complex in [
            "gradient", "image", "opacity", "blend", "filter", "unparsed",
        ] {
            let background = BackgroundObservation {
                complex: Some(complex.into()),
                ..Default::default()
            };
            let outcome = classify_contrast(Some(&[0.0, 0.0, 0.0, 1.0]), &background, 16.0, 400.0);
            assert_eq!(outcome.status, "review", "{complex}");
            assert!(outcome.ratio.is_none());
        }
        let dark_canvas = BackgroundObservation {
            base: "canvas".into(),
            canvas_dark: true,
            ..Default::default()
        };
        assert_eq!(
            classify_contrast(Some(&[0.0, 0.0, 0.0, 1.0]), &dark_canvas, 16.0, 400.0).status,
            "review"
        );
        let unresolved = BackgroundObservation {
            base: "unresolved".into(),
            ..Default::default()
        };
        assert_eq!(
            classify_contrast(Some(&[0.0, 0.0, 0.0, 1.0]), &unresolved, 16.0, 400.0).status,
            "review"
        );
        assert_eq!(
            classify_contrast(None, &solid([255.0; 3]), 16.0, 400.0).status,
            "unsupported"
        );
    }

    fn element(kind: &str) -> AuditElement {
        AuditElement {
            kind: kind.into(),
            reference: Some("r7".into()),
            tag: "button".into(),
            role: "button".into(),
            selector: Some("main > button:nth-of-type(2)".into()),
            selector_unique: true,
            ..Default::default()
        }
    }

    #[test]
    fn s043_r04_rules_classify_names_alt_and_labels() {
        let mut unnamed = element("interactive");
        unnamed.name = "  ".into();
        let mut named = element("interactive");
        named.name = "Guardar".into();
        named.role_name_unique = true;
        let mut img_missing = element("image");
        img_missing.tag = "img".into();
        img_missing.role = "img".into();
        let mut img_decorative = img_missing.clone();
        img_decorative.alt = Some(String::new());
        img_decorative.decorative = true;
        let mut img_named = img_missing.clone();
        img_named.alt = Some("Logo".into());
        img_named.name = "Logo".into();
        let mut field = element("control");
        field.tag = "input".into();
        field.role = "textbox".into();
        field.placeholder = true;
        let mut labelled = field.clone();
        labelled.label_sources = vec!["label".into()];
        let mut broken = field.clone();
        broken.label_sources = vec!["aria-labelledby".into()];
        broken.broken_labelledby = true;
        let mut orphan = element("orphanLabel");
        orphan.tag = "label".into();
        orphan.for_id = Some("nope".into());
        let observation = AuditObservation {
            elements: vec![
                unnamed,
                named,
                img_missing,
                img_decorative,
                img_named,
                field,
                labelled,
                broken,
                orphan,
            ],
            ..Default::default()
        };
        let findings = evaluate_observation(&observation, &context(all_rules()), true);
        let statuses: Vec<(&str, &str)> = findings
            .iter()
            .map(|f| (f.rule_id.as_str(), f.status.as_str()))
            .collect();
        assert_eq!(
            statuses,
            [
                ("name.interactive", "fail"),
                ("name.interactive", "pass"),
                ("img.alt", "fail"),
                ("img.alt", "pass"),
                ("img.alt", "pass"),
                ("form.label", "fail"),
                ("form.label", "pass"),
                ("form.label", "fail"),
                ("form.label", "fail"),
            ]
        );
        assert!(findings[5].reason.contains("placeholder"));
        assert!(findings[7].reason.contains("aria-labelledby"));
        // Every result carries rule, location, reason and coverage.
        for finding in &findings {
            assert!(!finding.reason.is_empty() && !finding.summary.is_empty());
            assert!(finding.locator.persistent(), "{finding:?}");
            assert_eq!(finding.coverage, "full");
            assert_eq!(finding.space_id, "s1");
        }
        // A rule subset only produces its own results.
        let only = evaluate_observation(&observation, &context(vec!["img.alt"]), true);
        assert!(only.iter().all(|f| f.rule_id == "img.alt") && only.len() == 3);
    }

    #[test]
    fn s043_r04_overflow_fail_vs_review_and_tolerance() {
        let mut wide = element("overflow");
        wide.tag = "div".into();
        wide.rect = AuditRect {
            x: 0.0,
            y: 10.0,
            width: 600.0,
            height: 20.0,
        };
        let scrolling = AuditObservation {
            document: Some(AuditDocument {
                scroll_width: 600.0,
                client_width: 390.0,
                root_overflow_x: Some("visible".into()),
            }),
            viewport_width: 390.0,
            elements: vec![wide.clone()],
            ..Default::default()
        };
        let findings = evaluate_observation(&scrolling, &context(all_rules()), true);
        assert_eq!(findings[0].rule_id, "overflow.document");
        assert_eq!(findings[0].status, "fail");
        assert_eq!(findings[0].units.as_deref(), Some("px"));
        assert_eq!(findings[1].status, "fail");
        assert_eq!(findings[1].observed["right"], json!(600.0));
        // Clipped by the root: the page does not scroll, the content is cut → review.
        let mut clipped = wide;
        clipped.clip = Some("root".into());
        let fits = AuditObservation {
            document: Some(AuditDocument {
                scroll_width: 390.5,
                client_width: 390.0,
                root_overflow_x: Some("hidden".into()),
            }),
            viewport_width: 390.0,
            elements: vec![clipped],
            ..Default::default()
        };
        let findings = evaluate_observation(&fits, &context(all_rules()), true);
        assert_eq!(
            findings[0].status, "pass",
            "sub-pixel width is within tolerance"
        );
        assert_eq!(findings[1].status, "review");
        assert_eq!(findings[1].coverage, "partial");
        // Scoped audits do not judge the whole document.
        let mut scoped = context(all_rules());
        scoped.scoped = true;
        assert!(
            evaluate_observation(&fits, &scoped, true)
                .iter()
                .all(|f| f.rule_id != "overflow.document")
        );
    }

    #[test]
    fn s043_r04_fingerprint_is_stable_ignores_refs_and_depends_on_viewport() {
        let mut a = element("interactive");
        a.name = String::new();
        let mut b = a.clone();
        b.reference = Some("r99".into());
        let observation = |e: AuditElement| AuditObservation {
            elements: vec![e],
            ..Default::default()
        };
        let first = evaluate_observation(&observation(a.clone()), &context(all_rules()), true);
        let again = evaluate_observation(&observation(b), &context(all_rules()), true);
        assert_eq!(
            first[0].fingerprint, again[0].fingerprint,
            "ref is not identity"
        );
        assert_eq!(first[0].finding_id, again[0].finding_id);
        assert_eq!(first[0].fingerprint.len(), 32);
        let mut desktop = context(all_rules());
        desktop.viewport = ViewportProfile {
            width: 1440,
            height: 900,
            dpr: 1.0,
            touch: false,
        };
        let other = evaluate_observation(&observation(a.clone()), &desktop, true);
        assert_ne!(first[0].fingerprint, other[0].fingerprint);
        // Frame context is part of the identity.
        let mut framed = a;
        framed.frame = Some("iframe#pay".into());
        let framed = evaluate_observation(&observation(framed), &context(all_rules()), true);
        assert_ne!(first[0].fingerprint, framed[0].fingerprint);
        assert_eq!(framed[0].locator.frame.as_deref(), Some("iframe#pay"));
    }

    #[test]
    fn s043_r04_locator_prefers_unique_role_name_then_verified_selector() {
        let mut named = element("interactive");
        named.name = "Enviar  pedido".into();
        named.role_name_unique = true;
        let locator = element_locator(&named);
        assert_eq!(locator.role.as_deref(), Some("button"));
        assert_eq!(locator.name.as_deref(), Some("Enviar pedido"));
        assert!(locator.selector.is_none());
        assert_eq!(locator.reference.as_deref(), Some("r7"));
        named.role_name_unique = false;
        let locator = element_locator(&named);
        assert!(locator.role.is_none());
        assert_eq!(
            locator.selector.as_deref(),
            Some("main > button:nth-of-type(2)")
        );
        assert!(locator.verified);
        // Text elements always go by selector (their text changes).
        let mut text = element("text");
        text.name = "Hola".into();
        text.role_name_unique = true;
        assert!(element_locator(&text).selector.is_some());
    }

    #[test]
    fn s043_r04_report_counts_everything_lists_bounded_non_pass_first() {
        let mut elements = Vec::new();
        for i in 0..5 {
            let mut e = element("interactive");
            e.selector = Some(format!("button:nth-of-type({i})"));
            if i % 2 == 0 {
                e.name = "ok".into();
            }
            elements.push(e);
        }
        let observation = AuditObservation {
            elements,
            ..Default::default()
        };
        let ctx = context(vec!["name.interactive"]);
        let findings = evaluate_observation(&observation, &ctx, true);
        let query = AuditQuery {
            space: "s1".into(),
            limit: Some(1),
            ..Default::default()
        };
        let report = build_audit_report(findings.clone(), &query, &ctx, json!({}));
        assert_eq!(report["summary"]["pass"], json!(3));
        assert_eq!(report["summary"]["fail"], json!(2));
        assert_eq!(report["summary"]["total"], json!(5));
        assert_eq!(report["byRule"]["name.interactive"]["fail"], json!(2));
        assert_eq!(report["findings"].as_array().unwrap().len(), 1);
        assert_eq!(report["findings"][0]["status"], "fail");
        assert_eq!(report["truncated"], json!(true));
        let all = AuditQuery {
            space: "s1".into(),
            include_passes: true,
            ..Default::default()
        };
        let report = build_audit_report(findings, &all, &ctx, json!({}));
        assert_eq!(report["listed"], json!(5));
        assert_eq!(report["findings"][4]["status"], "pass");
    }

    #[test]
    fn s043_r04_duplicate_locators_get_distinct_ids_same_fingerprint() {
        let mut a = element("interactive");
        a.selector = Some("button".into());
        a.selector_unique = false;
        let observation = AuditObservation {
            elements: vec![a.clone(), a],
            ..Default::default()
        };
        let ctx = context(all_rules());
        let report = build_audit_report(
            evaluate_observation(&observation, &ctx, true),
            &AuditQuery {
                space: "s1".into(),
                ..Default::default()
            },
            &ctx,
            json!({}),
        );
        let findings = report["findings"].as_array().unwrap();
        assert_ne!(findings[0]["findingId"], findings[1]["findingId"]);
        assert_eq!(findings[0]["fingerprint"], findings[1]["fingerprint"]);
        assert!(findings[1]["findingId"].as_str().unwrap().ends_with("#2"));
    }

    #[test]
    fn s043_r04_query_validation() {
        let parse = |value: Value| serde_json::from_value::<AuditQuery>(value);
        let ok =
            parse(json!({"space":"s","rules":["contrast.text","img.alt"],"limit":10})).unwrap();
        assert!(ok.validate().is_ok());
        assert_eq!(ok.selected_rules().unwrap(), ["img.alt", "contrast.text"]);
        let all = parse(json!({"space":"s"})).unwrap();
        assert_eq!(all.selected_rules().unwrap().len(), AUDIT_RULES.len());
        assert_eq!(all.limit(), DEFAULT_AUDIT_LIMIT);
        for (bad, why) in [
            (json!({"space":"s","rules":["nope"]}), "unknown rule"),
            (json!({"space":"s","rules":[]}), "empty rules"),
            (json!({"space":"s","limit":0}), "limit 0"),
            (json!({"space":"s","limit":201}), "limit too big"),
            (json!({"rules":["img.alt"]}), "no space"),
            (json!({"space":"s","scope":{"role":""}}), "empty scope"),
        ] {
            let query = parse(bad).unwrap();
            let error = query.validate().unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{why}");
        }
        assert!(
            parse(json!({"space":"s","lease":"x"})).is_err(),
            "no lease field"
        );
        let error = parse(json!({"space":"s","rules":["nope"]}))
            .unwrap()
            .validate()
            .unwrap_err();
        assert!(
            error.message.contains("contrast.text"),
            "lists the inventory"
        );
    }

    #[test]
    fn s043_r04_audit_command_is_read_only_and_per_space() {
        let command: Command = serde_json::from_value(json!({
            "method": "audit",
            "params": {"space": "s", "rules": ["contrast.text"], "crossOriginFrames": true}
        }))
        .unwrap();
        assert!(command.validate().is_ok());
        assert!(!command.requires_lease());
        assert_eq!(content_command_space(&command), Some("s"));
        let bad: Command = serde_json::from_value(json!({
            "method": "audit", "params": {"space": "s", "rules": ["x"]}
        }))
        .unwrap();
        assert_eq!(bad.validate().unwrap_err().code, "INVALID_ARGUMENT");
        // Read-only observation never enters a re-execution plan.
        assert!(!evidence_op_has_effects("audit"));
    }

    #[test]
    fn s043_r04_capability_publishes_the_inventory() {
        let capability = audit_capability();
        let ids: Vec<&str> = capability["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, AUDIT_RULES.map(|r| r.id));
        assert_eq!(capability["contrast"]["normal"], json!(4.5));
        assert_eq!(capability["contrast"]["large"], json!(3.0));
        assert_eq!(capability["readOnly"], json!(true));
    }

    #[test]
    fn s043_r04_coverage_lists_uncovered_frames_as_partial() {
        let observation = AuditObservation {
            same_origin_frames: 1,
            ..Default::default()
        };
        let uncovered = [AuditFrameNote {
            selector: Some("iframe#ads".into()),
            origin: Some("http://127.0.0.1:9".into()),
            reason: "cross-origin".into(),
            ..Default::default()
        }];
        let coverage = audit_coverage(&observation, 0, &uncovered, false, &all_rules());
        assert_eq!(coverage["partial"], json!(true));
        assert_eq!(coverage["frames"]["uncovered"][0]["selector"], "iframe#ads");
        assert!(
            coverage["notes"][0]
                .as_str()
                .unwrap()
                .contains("crossOriginFrames")
        );
        let full = audit_coverage(&observation, 1, &[], false, &all_rules());
        assert_eq!(full["partial"], json!(false));
    }

    fn align_value(deltas: &[f64], tolerance: f64) -> Value {
        let within = deltas.iter().filter(|d| d.abs() <= tolerance).count();
        let max_abs = deltas.iter().fold(0.0_f64, |a, d| a.max(d.abs()));
        json!({
            "axis": "x", "mode": "start", "pairing": "oneToMany",
            "pairs": deltas.iter().map(|d| json!({"from":{"ref":"r1"},"to":{"ref":"r2"},"delta": d})).collect::<Vec<_>>(),
            "summary": {"pairs": deltas.len(), "maxAbsDelta": max_abs, "meanDelta": 0.0,
                        "tolerance": tolerance, "withinTolerance": within,
                        "allWithinTolerance": within == deltas.len()},
        })
    }

    fn align_query(tolerance: Option<f64>, from_ref: bool) -> CanopyQuery {
        serde_json::from_value(json!({
            "space": "s1", "action": "align", "axis": "x", "mode": "start",
            "from": if from_ref { json!({"ref":"r1"}) } else { json!({"selector":"h2.title"}) },
            "to": {"role": "textbox", "name": "Ciudad"},
            "tolerance": tolerance,
        }))
        .unwrap()
    }

    #[test]
    fn s043_r06_alignment_finding_and_rerunnable_check() {
        let defect = align_value(&[0.0, 6.0], 0.5);
        let (finding, check) =
            align_finding("s1", profile(), &align_query(Some(0.5), false), &defect).unwrap();
        assert_eq!(finding.rule_id, "align.x.start");
        assert_eq!(finding.status, "fail");
        assert_eq!(finding.units.as_deref(), Some("px"));
        assert_eq!(finding.tolerance, Some(0.5));
        assert_eq!(finding.observed["maxAbsDelta"], json!(6.0));
        assert_eq!(finding.locator.role.as_deref(), Some("textbox"));
        assert_eq!(
            finding.related.as_ref().unwrap().selector.as_deref(),
            Some("h2.title")
        );
        let check = check.expect("persistent locators give a check");
        assert_eq!(check["op"], "canopy");
        assert_eq!(check["assert"], json!(true));
        assert_eq!(check["tolerance"], json!(0.5));
        assert_eq!(check["from"], json!({"selector":"h2.title"}));
        // The check is a valid plan step / canopy query.
        let step: CanopyQuery = serde_json::from_value({
            let mut q = check.clone();
            q.as_object_mut().unwrap().remove("op");
            q
        })
        .unwrap();
        assert!(step.validate().is_ok());
        // Same finding after the fix: same fingerprint, now pass.
        let fixed = align_value(&[0.0, 0.25], 0.5);
        let (after, _) =
            align_finding("s1", profile(), &align_query(Some(0.5), false), &fixed).unwrap();
        assert_eq!(after.status, "pass");
        assert_eq!(after.fingerprint, finding.fingerprint);
        // A ref side has no persistent check; no tolerance → no finding.
        let (_, none) =
            align_finding("s1", profile(), &align_query(Some(0.5), true), &defect).unwrap();
        assert!(none.is_none());
        assert!(align_finding("s1", profile(), &align_query(None, false), &defect).is_none());
    }

    #[test]
    fn s043_r06_align_assertion_fails_before_and_passes_after_the_fix() {
        let error = align_assertion(&align_value(&[0.0, 6.0], 0.5)).unwrap_err();
        assert_eq!(error.code, "EXPECT_FAILED");
        let details = error.details.unwrap();
        assert_eq!(details["reason"], "misaligned");
        assert_eq!(details["outOfTolerance"].as_array().unwrap().len(), 1);
        assert_eq!(details["units"], "px");
        assert!(align_assertion(&align_value(&[0.0, 0.5], 0.5)).is_ok());
    }

    #[test]
    fn s043_r03_compare_query_validation() {
        let query = |value: Value| serde_json::from_value::<CanopyQuery>(value).unwrap();
        let ok = query(
            json!({"space":"a","action":"compare","spaces":["b","c"],"read":"style",
            "selector":"button.cta","properties":["border-radius"]}),
        );
        match ok.parse().unwrap() {
            CanopyRequest::Compare { read, spaces } => {
                assert_eq!(spaces, ["a", "b", "c"]);
                assert!(matches!(*read, CanopyRequest::Style { .. }));
            }
            other => panic!("{other:?}"),
        }
        assert!(!ok.requires_lease(), "compare is read-only");
        let align = query(
            json!({"space":"a","action":"compare","spaces":["b"],"read":"align",
            "from":{"selector":"h2"},"to":{"selector":"input"},"axis":"x","tolerance":1}),
        );
        assert!(align.validate().is_ok());
        for (bad, why) in [
            (
                json!({"space":"a","action":"compare","read":"style","selector":"b"}),
                "no spaces",
            ),
            (
                json!({"space":"a","action":"compare","spaces":[],"read":"style","selector":"b"}),
                "empty",
            ),
            (
                json!({"space":"a","action":"compare","spaces":["b","c","d","e"],"read":"style","selector":"b"}),
                "five spaces",
            ),
            (
                json!({"space":"a","action":"compare","spaces":["a"],"read":"style","selector":"b"}),
                "base repeated",
            ),
            (
                json!({"space":"a","action":"compare","spaces":["b","b"],"read":"style","selector":"b"}),
                "duplicate",
            ),
            (
                json!({"space":"a","action":"compare","spaces":["b"],"read":"font","selector":"b"}),
                "read font",
            ),
            (
                json!({"space":"a","action":"compare","spaces":["b"],"selector":"b"}),
                "no read",
            ),
            (
                json!({"space":"a","action":"compare","spaces":["b"],"read":"style"}),
                "inner invalid",
            ),
            (
                json!({"space":"a","action":"compare","spaces":["b"],"read":"style","ref":"r1"}),
                "refs are per space",
            ),
            (
                json!({"space":"a","action":"style","selector":"b","spaces":["b"]}),
                "spaces only for compare",
            ),
            (
                json!({"space":"a","action":"style","selector":"b","assert":true}),
                "assert only for align",
            ),
            (
                json!({"space":"a","action":"align","from":{"selector":"a"},"to":{"selector":"b"},"axis":"x","assert":true}),
                "assert needs tolerance",
            ),
        ] {
            assert_eq!(
                query(bad).validate().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{why}"
            );
        }
        let asserted = query(json!({"space":"a","action":"align","from":{"selector":"a"},
            "to":{"selector":"b"},"axis":"x","tolerance":0.5,"assert":true}));
        assert!(matches!(
            asserted.parse().unwrap(),
            CanopyRequest::Align { assert: true, .. }
        ));
    }

    #[test]
    fn s043_r03_compare_style_reports_values_status_and_differences() {
        let one = |width: f64, radius: &str| {
            Ok(
                json!({"total": 1, "matches": [{"ref":"r3","selector":"button.cta","name":"Comprar",
                "rect":{"x":0,"y":0,"width":width,"height":40},"visible":true,
                "values":{"border-radius": radius, "color":"rgb(0, 0, 0)"}}]}),
            )
        };
        let results = vec![
            ("mobile".to_string(), one(358.0, "4px")),
            ("desktop".to_string(), one(160.0, "8px")),
            ("tablet".to_string(), Ok(json!({"total": 0, "matches": []}))),
            (
                "wide".to_string(),
                Ok(json!({"total": 2, "matches": [
                    {"ref":"r1","selector":"a","rect":{}}, {"ref":"r2","selector":"b","rect":{}}]})),
            ),
        ];
        let report = compare_canopy("style", &results);
        assert_eq!(report["base"], "mobile");
        assert_eq!(report["comparable"], json!(2));
        let statuses: Vec<&str> = report["spaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["status"].as_str().unwrap())
            .collect();
        assert_eq!(statuses, ["ok", "ok", "notFound", "ambiguous"]);
        assert_eq!(report["spaces"][3]["matches"].as_array().unwrap().len(), 2);
        let fields: Vec<&str> = report["differences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["field"].as_str().unwrap())
            .collect();
        assert_eq!(fields, ["box.width", "border-radius"]);
        assert_eq!(report["differences"][1]["values"]["desktop"], "8px");
        assert!(report["same"].as_array().unwrap().contains(&json!("color")));
    }

    #[test]
    fn s043_r03_compare_align_maps_missing_and_ambiguous_sides() {
        let ok = |max: f64| Ok(json!({"align": align_value(&[max], 1.0)}));
        let results = vec![
            ("a".to_string(), ok(0.0)),
            ("b".to_string(), ok(6.0)),
            (
                "c".to_string(),
                Err(CommandError::new(
                    "NO_MATCH",
                    "align `to` matches no visible element",
                )),
            ),
            (
                "d".to_string(),
                Err(CommandError::invalid_argument(
                    "align pairs one `from` with every `to`…",
                )),
            ),
        ];
        let report = compare_canopy("align", &results);
        let statuses: Vec<&str> = report["spaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["status"].as_str().unwrap())
            .collect();
        assert_eq!(statuses, ["ok", "ok", "notFound", "ambiguous"]);
        let fields: Vec<&str> = report["differences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["field"].as_str().unwrap())
            .collect();
        assert!(fields.contains(&"summary.maxAbsDelta"));
        assert!(fields.contains(&"summary.allWithinTolerance"));
        let lonely = compare_canopy("align", &results[2..]);
        assert!(lonely["note"].is_string());
    }
}
