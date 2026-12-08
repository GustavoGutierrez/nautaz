//! Spec 023: `expect` — deterministic assertions with retry and visual diff.
//!
//! Pure logic only: request validation, the pass/fail decision from a raw page
//! observation, `not`, uniqueness, redaction of `actual`, messages and result shapes. The
//! CEF adapter only observes (probe) and retries until the deadline.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Longest expected text/value/URL/title/attribute accepted.
pub const EXPECT_MAX_TEXT_CHARS: usize = 2_000;
/// Longest regular expression accepted (the `regex` engine is linear; this bounds memory).
pub const EXPECT_MAX_REGEX_CHARS: usize = 1_000;
/// Characters of a text/value shown in `actual` (longer ones carry `actualTruncated`).
pub const EXPECT_ACTUAL_MAX_CHARS: usize = 200;
/// Candidates listed for `noMatch`/`ambiguous`.
pub const EXPECT_MAX_CANDIDATES: usize = 5;
/// Candidate names are cut at this length.
pub const EXPECT_CANDIDATE_NAME_CHARS: usize = 80;
pub const EXPECT_MIN_POLL_MS: u64 = 10;
pub const EXPECT_MAX_POLL_MS: u64 = 1_000;
/// `kind:"screenshot"` never captures more often than this.
pub const EXPECT_VISUAL_MIN_POLL_MS: u64 = 250;
/// Page text read per attempt for `kind:"text"` without a locator.
pub const EXPECT_PAGE_TEXT_MAX_CHARS: usize = 500_000;
/// Elements the probe details per attempt (one more than the candidates, to see `>1`).
pub const EXPECT_PROBE_MATCH_LIMIT: usize = EXPECT_MAX_CANDIDATES + 1;
/// Masks per visual assertion.
pub const EXPECT_MAX_MASKS: usize = 16;
pub const EXPECT_DEFAULT_THRESHOLD: f64 = 0.1;
/// Spec 029 (P6): antialiased pixels are reported apart and do not fail a visual
/// assertion unless `ignoreAntialiasing:false`.
pub const EXPECT_DEFAULT_IGNORE_ANTIALIASING: bool = true;

pub const EXPECT_KINDS: [&str; 8] = [
    "text",
    "url",
    "title",
    "count",
    "state",
    "value",
    "attribute",
    "screenshot",
];
pub const EXPECT_STATES: [&str; 8] = [
    "visible",
    "hidden",
    "enabled",
    "disabled",
    "checked",
    "unchecked",
    "focused",
    "editable",
];
pub const LOCATOR_STRATEGIES: [&str; 4] = ["ref", "role", "text", "selector"];

/// How a string is compared. `exact` and `equals` are synonyms (whole string).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MatchMode {
    Contains,
    Exact,
    Equals,
    Regex,
}
impl MatchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Contains => "contains",
            Self::Exact => "exact",
            Self::Equals => "equals",
            Self::Regex => "regex",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ElementState {
    Visible,
    Hidden,
    Enabled,
    Disabled,
    Checked,
    Unchecked,
    Focused,
    Editable,
}
impl ElementState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden => "hidden",
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::Checked => "checked",
            Self::Unchecked => "unchecked",
            Self::Focused => "focused",
            Self::Editable => "editable",
        }
    }
}

/// A region excluded from the visual comparison: an element (`ref`) or a rectangle in
/// viewport CSS pixels.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaskArea {
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// One assertion (`assert` of the request).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Assertion {
    Text {
        text: String,
        #[serde(rename = "match", default, skip_serializing_if = "Option::is_none")]
        mode: Option<MatchMode>,
        #[serde(rename = "ignoreCase", default)]
        ignore_case: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locator: Option<Locator>,
    },
    Url {
        url: String,
        #[serde(rename = "match", default, skip_serializing_if = "Option::is_none")]
        mode: Option<MatchMode>,
    },
    Title {
        title: String,
        #[serde(rename = "match", default, skip_serializing_if = "Option::is_none")]
        mode: Option<MatchMode>,
    },
    Count {
        locator: Locator,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        equals: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<u32>,
    },
    State {
        locator: Locator,
        state: ElementState,
    },
    Value {
        locator: Locator,
        value: String,
        #[serde(rename = "match", default, skip_serializing_if = "Option::is_none")]
        mode: Option<MatchMode>,
    },
    Attribute {
        locator: Locator,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(rename = "match", default, skip_serializing_if = "Option::is_none")]
        mode: Option<MatchMode>,
    },
    #[serde(rename_all = "camelCase")]
    Screenshot {
        baseline: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<CaptureMode>,
        #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<CaptureClip>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        threshold: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_diff_pixels: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_diff_ratio: Option<f64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mask: Vec<MaskArea>,
        #[serde(default)]
        update_baseline: bool,
        /// Spec 029: `false` counts antialiased pixels as differences (pixelmatch
        /// `includeAA`); default [`EXPECT_DEFAULT_IGNORE_ANTIALIASING`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ignore_antialiasing: Option<bool>,
    },
}

/// `expect` request: one assertion, retried until `timeoutMs`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExpectQuery {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub space: String,
    #[serde(rename = "assert", deserialize_with = "deserialize_assertion")]
    pub assertion: Assertion,
    #[serde(default)]
    pub not: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_ms: Option<u64>,
    /// Only meaningful with `updateBaseline` (it writes a file other runs use).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
    /// Spec 029 R1: also resolve the locator (or read the page text) inside cross-origin
    /// frames (OOPIF), like `snapshot crossOriginFrames`. Opt-in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cross_origin_frames: bool,
}

/// Why an attempt did not pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpectReason {
    Mismatch,
    NoMatch,
    Ambiguous,
    SizeMismatch,
    EnvironmentMismatch,
}
impl ExpectReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mismatch => "mismatch",
            Self::NoMatch => "noMatch",
            Self::Ambiguous => "ambiguous",
            Self::SizeMismatch => "sizeMismatch",
            Self::EnvironmentMismatch => "environmentMismatch",
        }
    }
}

/// One element as the probe observed it (raw flags; the probe never decides).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ElementObservation {
    #[serde(rename = "ref")]
    pub reference: String,
    pub tag: String,
    pub role: String,
    pub name: String,
    pub visible: bool,
    pub enabled: bool,
    /// `None` when the element is not checkable.
    pub checked: Option<bool>,
    pub focused: bool,
    pub editable: bool,
    pub sensitive: bool,
    pub value: Option<String>,
    pub has_attribute: bool,
    pub attribute: Option<String>,
    pub text: Option<String>,
    /// Spec 029 R1: the cross-origin frame (`f<n>`) of the element; `None` in the main
    /// document and its same-origin frames.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<String>,
}

/// What one attempt saw: host state (URL/title) plus the probe's page text or elements.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExpectObservation {
    pub url: String,
    pub title: String,
    pub page_text: Option<String>,
    pub page_text_truncated: bool,
    /// Matching elements (visible ones; the element itself for a `ref`), up to
    /// [`EXPECT_PROBE_MATCH_LIMIT`].
    pub matches: Vec<ElementObservation>,
    /// Number of matching elements (may exceed `matches.len()`).
    pub total: u32,
    /// For `noMatch`: nearby elements (same role) to suggest.
    pub near: Vec<ElementObservation>,
}

/// The decision of one attempt.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpectOutcome {
    pub passed: bool,
    pub reason: Option<ExpectReason>,
    pub actual: Value,
    pub candidates: Vec<Value>,
    /// A sensitive field was involved: `expected` values are redacted too.
    pub sensitive: bool,
}

const REDACTED_VALUE: &str = "[redacted]";

fn check_expected_text(field: &str, value: &str, allow_empty: bool) -> Result<(), CommandError> {
    if !allow_empty && value.trim().is_empty() {
        return Err(CommandError::invalid_argument(format!(
            "expect {field} must not be empty"
        )));
    }
    if value.chars().count() > EXPECT_MAX_TEXT_CHARS {
        return Err(CommandError::invalid_argument(format!(
            "expect {field} exceeds {EXPECT_MAX_TEXT_CHARS} characters"
        )));
    }
    Ok(())
}

fn compile_regex(pattern: &str) -> Result<regex::Regex, CommandError> {
    if pattern.chars().count() > EXPECT_MAX_REGEX_CHARS {
        return Err(CommandError::invalid_argument(format!(
            "expect regex exceeds {EXPECT_MAX_REGEX_CHARS} characters"
        )));
    }
    regex::RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .build()
        .map_err(|error| CommandError::invalid_argument(format!("invalid expect regex: {error}")))
}

fn check_mode(
    field: &str,
    value: &str,
    mode: Option<MatchMode>,
    allowed: &[MatchMode],
) -> Result<(), CommandError> {
    if let Some(mode) = mode {
        if !allowed.contains(&mode) {
            return Err(CommandError::invalid_argument(format!(
                "expect {field} does not accept match {:?}",
                mode.as_str()
            )));
        }
        if mode == MatchMode::Regex {
            compile_regex(value)?;
        }
    }
    Ok(())
}

const ALL_MODES: [MatchMode; 4] = [
    MatchMode::Contains,
    MatchMode::Exact,
    MatchMode::Equals,
    MatchMode::Regex,
];
const TEXT_MODES: [MatchMode; 3] = [MatchMode::Contains, MatchMode::Exact, MatchMode::Equals];

/// The capture mode of a visual assertion: explicit, else `element` with a ref, `clip` with
/// a clip, `viewport` otherwise.
pub fn screenshot_mode(
    mode: Option<CaptureMode>,
    reference: Option<&str>,
    clip: Option<&CaptureClip>,
) -> CaptureMode {
    mode.unwrap_or(if reference.is_some() {
        CaptureMode::Element
    } else if clip.is_some() {
        CaptureMode::Clip
    } else {
        CaptureMode::Viewport
    })
}

fn validate_mask(mask: &MaskArea) -> Result<(), CommandError> {
    let rect = [
        mask.x.is_some(),
        mask.y.is_some(),
        mask.width.is_some(),
        mask.height.is_some(),
    ];
    match (&mask.reference, rect) {
        (Some(reference), [false, false, false, false]) => validate_reference(reference),
        (None, [true, true, true, true]) => {
            if mask.width == Some(0) || mask.height == Some(0) {
                Err(CommandError::invalid_argument(
                    "mask width and height must be > 0",
                ))
            } else {
                Ok(())
            }
        }
        _ => Err(CommandError::invalid_argument(
            "each mask is {ref} or {x, y, width, height} (viewport CSS px)",
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_screenshot(
    baseline: &str,
    mode: Option<CaptureMode>,
    reference: Option<&str>,
    revision: Option<u64>,
    clip: Option<&CaptureClip>,
    threshold: Option<f64>,
    max_diff_pixels: Option<u64>,
    max_diff_ratio: Option<f64>,
    mask: &[MaskArea],
) -> Result<(), CommandError> {
    validate_baseline_name(baseline)?;
    match screenshot_mode(mode, reference, clip) {
        CaptureMode::FullPage => {
            return Err(CommandError::invalid_argument(
                "expect screenshot supports viewport, element or clip (not fullPage)",
            ));
        }
        CaptureMode::Viewport => {
            if reference.is_some() || revision.is_some() || clip.is_some() {
                return Err(CommandError::invalid_argument(
                    "viewport screenshot does not accept ref, revision or clip",
                ));
            }
        }
        CaptureMode::Element => {
            if clip.is_some() {
                return Err(CommandError::invalid_argument(
                    "element screenshot does not accept clip",
                ));
            }
            let Some(reference) = reference else {
                return Err(CommandError::invalid_argument(
                    "element screenshot requires ref",
                ));
            };
            validate_reference(reference)?;
        }
        CaptureMode::Clip => {
            if reference.is_some() || revision.is_some() {
                return Err(CommandError::invalid_argument(
                    "clip screenshot does not accept ref or revision",
                ));
            }
            let Some(clip) = clip else {
                return Err(CommandError::invalid_argument(
                    "clip screenshot requires clip",
                ));
            };
            clip.validate()?;
        }
    }
    if threshold.is_some_and(|t| !(0.0..=1.0).contains(&t)) {
        return Err(CommandError::invalid_argument("threshold must be 0..=1"));
    }
    if max_diff_ratio.is_some_and(|r| !(0.0..=1.0).contains(&r)) {
        return Err(CommandError::invalid_argument("maxDiffRatio must be 0..=1"));
    }
    if max_diff_pixels.is_some() && max_diff_ratio.is_some() {
        return Err(CommandError::invalid_argument(
            "use maxDiffPixels or maxDiffRatio, not both",
        ));
    }
    if mask.len() > EXPECT_MAX_MASKS {
        return Err(CommandError::invalid_argument(format!(
            "at most {EXPECT_MAX_MASKS} masks"
        )));
    }
    mask.iter().try_for_each(validate_mask)
}

impl ExpectQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.timeout_ms.is_some_and(|t| t > MAX_TIMEOUT_MS) {
            return Err(CommandError::invalid_argument(format!(
                "expect timeoutMs must be 0..={MAX_TIMEOUT_MS}"
            )));
        }
        if self
            .poll_ms
            .is_some_and(|p| !(EXPECT_MIN_POLL_MS..=EXPECT_MAX_POLL_MS).contains(&p))
        {
            return Err(CommandError::invalid_argument(format!(
                "expect pollMs must be {EXPECT_MIN_POLL_MS}..={EXPECT_MAX_POLL_MS}"
            )));
        }
        if self.cross_origin_frames {
            let applies = match &self.assertion {
                Assertion::Text { locator: None, .. } => true,
                Assertion::Url { .. } | Assertion::Title { .. } | Assertion::Screenshot { .. } => {
                    false
                }
                _ => !matches!(
                    self.locator().map(Locator::strategy),
                    Some(Ok(LocatorStrategy::Ref { .. }))
                ),
            };
            if !applies {
                return Err(CommandError::invalid_argument(
                    "crossOriginFrames applies to role/name, text and selector locators and to page text (not url, title, screenshot or a ref, which already names its frame)",
                ));
            }
        }
        if self.lease.is_some() && !self.requires_lease() {
            return Err(CommandError::invalid_argument(
                "expect only takes a lease with updateBaseline (it is read-only otherwise)",
            ));
        }
        match &self.assertion {
            Assertion::Text {
                text,
                mode,
                locator,
                ..
            } => {
                check_expected_text("text", text, false)?;
                check_mode("text", text, *mode, &TEXT_MODES)?;
                locator.as_ref().map_or(Ok(()), Locator::validate)
            }
            Assertion::Url { url, mode } => {
                check_expected_text("url", url, false)?;
                check_mode("url", url, *mode, &ALL_MODES)
            }
            Assertion::Title { title, mode } => {
                check_expected_text("title", title, false)?;
                check_mode("title", title, *mode, &ALL_MODES)
            }
            Assertion::Count {
                locator,
                equals,
                min,
                max,
            } => {
                locator.validate()?;
                match (equals, min, max) {
                    (None, None, None) => Err(CommandError::invalid_argument(
                        "count needs equals, min or max",
                    )),
                    (Some(_), Some(_), _) | (Some(_), _, Some(_)) => Err(
                        CommandError::invalid_argument("count takes equals or min/max, not both"),
                    ),
                    (_, Some(min), Some(max)) if min > max => {
                        Err(CommandError::invalid_argument("count min must be <= max"))
                    }
                    _ => Ok(()),
                }
            }
            Assertion::State { locator, .. } => locator.validate(),
            Assertion::Value {
                locator,
                value,
                mode,
            } => {
                locator.validate()?;
                check_expected_text("value", value, true)?;
                check_mode("value", value, *mode, &ALL_MODES)
            }
            Assertion::Attribute {
                locator,
                name,
                value,
                mode,
            } => {
                locator.validate()?;
                check_expected_text("attribute name", name, false)?;
                if name.chars().count() > 200 {
                    return Err(CommandError::invalid_argument(
                        "attribute name exceeds 200 characters",
                    ));
                }
                match value {
                    Some(value) => {
                        check_expected_text("attribute value", value, true)?;
                        check_mode("attribute value", value, *mode, &ALL_MODES)
                    }
                    None if mode.is_some() => Err(CommandError::invalid_argument(
                        "attribute match requires value",
                    )),
                    None => Ok(()),
                }
            }
            Assertion::Screenshot {
                baseline,
                mode,
                reference,
                revision,
                clip,
                threshold,
                max_diff_pixels,
                max_diff_ratio,
                mask,
                ..
            } => {
                if self.not {
                    return Err(CommandError::invalid_argument(
                        "not is not supported for screenshot assertions",
                    ));
                }
                validate_screenshot(
                    baseline,
                    *mode,
                    reference.as_deref(),
                    *revision,
                    clip.as_ref(),
                    *threshold,
                    *max_diff_pixels,
                    *max_diff_ratio,
                    mask,
                )
            }
        }
    }
    pub fn kind_name(&self) -> &'static str {
        match self.assertion {
            Assertion::Text { .. } => "text",
            Assertion::Url { .. } => "url",
            Assertion::Title { .. } => "title",
            Assertion::Count { .. } => "count",
            Assertion::State { .. } => "state",
            Assertion::Value { .. } => "value",
            Assertion::Attribute { .. } => "attribute",
            Assertion::Screenshot { .. } => "screenshot",
        }
    }
    /// `updateBaseline` writes a reference file: lease-gated when the space has a lease.
    pub fn requires_lease(&self) -> bool {
        matches!(
            self.assertion,
            Assertion::Screenshot {
                update_baseline: true,
                ..
            }
        )
    }
    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS)
    }
    /// Spec 029: whether a visual assertion ignores antialiased pixels.
    pub fn ignore_antialiasing(&self) -> bool {
        match &self.assertion {
            Assertion::Screenshot {
                ignore_antialiasing,
                ..
            } => ignore_antialiasing.unwrap_or(EXPECT_DEFAULT_IGNORE_ANTIALIASING),
            _ => EXPECT_DEFAULT_IGNORE_ANTIALIASING,
        }
    }
    pub fn effective_poll_ms(&self) -> u64 {
        let poll = self.poll_ms.unwrap_or(DEFAULT_POLL_MS);
        if matches!(self.assertion, Assertion::Screenshot { .. }) {
            poll.max(EXPECT_VISUAL_MIN_POLL_MS)
        } else {
            poll
        }
    }
    /// The locator of element assertions (`text` only when it has one).
    pub fn locator(&self) -> Option<&Locator> {
        match &self.assertion {
            Assertion::Text { locator, .. } => locator.as_ref(),
            Assertion::Count { locator, .. }
            | Assertion::State { locator, .. }
            | Assertion::Value { locator, .. }
            | Assertion::Attribute { locator, .. } => Some(locator),
            _ => None,
        }
    }
    /// Probe options; `None` when the host state answers (URL, title) or for screenshots.
    pub fn probe_options(&self) -> Option<Value> {
        match &self.assertion {
            Assertion::Url { .. } | Assertion::Title { .. } | Assertion::Screenshot { .. } => None,
            Assertion::Text { locator: None, .. } => Some(json!({
                "mode": "pageText",
                "maxChars": EXPECT_PAGE_TEXT_MAX_CHARS,
            })),
            assertion => {
                let locator = self.locator()?;
                let role = matches!(locator.strategy(), Ok(LocatorStrategy::Role { .. }));
                Some(json!({
                    "mode": "elements",
                    "locator": locator.probe_options(),
                    "limit": EXPECT_PROBE_MATCH_LIMIT,
                    "attribute": match assertion {
                        Assertion::Attribute { name, .. } => Value::String(name.clone()),
                        _ => Value::Null,
                    },
                    "text": matches!(assertion, Assertion::Text { .. }),
                    "value": matches!(assertion, Assertion::Value { .. }),
                    "near": role,
                    "maxChars": EXPECT_MAX_TEXT_CHARS * 2,
                }))
            }
        }
    }
    /// The `expected` object of results, errors and evidence.
    pub fn expected_json(&self, sensitive: bool) -> Value {
        let shown = |value: &str| {
            if sensitive {
                REDACTED_VALUE.to_string()
            } else {
                value.to_string()
            }
        };
        let locator = |locator: &Locator| serde_json::to_value(locator).unwrap_or(Value::Null);
        match &self.assertion {
            Assertion::Text {
                text,
                mode,
                ignore_case,
                locator: element,
            } => {
                let mut value = json!({
                    "text": text,
                    "match": mode.unwrap_or(MatchMode::Contains).as_str(),
                });
                if *ignore_case {
                    value["ignoreCase"] = json!(true);
                }
                if let Some(element) = element {
                    value["locator"] = locator(element);
                }
                value
            }
            Assertion::Url { url, mode } => {
                json!({"url": url, "match": mode.unwrap_or(MatchMode::Contains).as_str()})
            }
            Assertion::Title { title, mode } => {
                json!({"title": title, "match": mode.unwrap_or(MatchMode::Contains).as_str()})
            }
            Assertion::Count {
                locator: element,
                equals,
                min,
                max,
            } => {
                let mut value = json!({"locator": locator(element)});
                for (key, bound) in [("equals", equals), ("min", min), ("max", max)] {
                    if let Some(bound) = bound {
                        value[key] = json!(bound);
                    }
                }
                value
            }
            Assertion::State {
                locator: element,
                state,
            } => json!({"locator": locator(element), "state": state.as_str()}),
            Assertion::Value {
                locator: element,
                value,
                mode,
            } => json!({
                "locator": locator(element),
                "value": shown(value),
                "match": mode.unwrap_or(MatchMode::Exact).as_str(),
            }),
            Assertion::Attribute {
                locator: element,
                name,
                value,
                mode,
            } => {
                let mut out = json!({"locator": locator(element), "name": name});
                if let Some(value) = value {
                    out["value"] = json!(if name.eq_ignore_ascii_case("value") {
                        shown(value)
                    } else {
                        value.clone()
                    });
                    out["match"] = json!(mode.unwrap_or(MatchMode::Exact).as_str());
                }
                out
            }
            Assertion::Screenshot {
                baseline,
                mode,
                reference,
                clip,
                threshold,
                max_diff_pixels,
                max_diff_ratio,
                mask,
                ..
            } => {
                let mut value = json!({
                    "baseline": baseline,
                    "mode": screenshot_mode(*mode, reference.as_deref(), clip.as_ref()).as_str(),
                    "threshold": threshold.unwrap_or(EXPECT_DEFAULT_THRESHOLD),
                    "masks": mask.len(),
                    "ignoreAntialiasing": self.ignore_antialiasing(),
                });
                if let Some(reference) = reference {
                    value["ref"] = json!(reference);
                }
                if let Some(clip) = clip {
                    value["clip"] = json!(clip);
                }
                match max_diff_ratio {
                    Some(ratio) => value["maxDiffRatio"] = json!(ratio),
                    None => value["maxDiffPixels"] = json!(max_diff_pixels.unwrap_or(0)),
                }
                value
            }
        }
    }
}

/// Host-side sensitive-field heuristic over the observed tag/role/name (the probe's
/// `isSensitiveField` flag is the primary signal).
fn sensitive_element(element: &ElementObservation) -> bool {
    element.sensitive
        || ((element.editable
            || element.value.is_some()
            || matches!(element.tag.as_str(), "input" | "textarea" | "select"))
            && sensitive_field_hint(&element.tag, &element.role, &element.name))
}

/// Cut to [`EXPECT_ACTUAL_MAX_CHARS`]; `true` when cut.
fn bounded(text: &str) -> (String, bool) {
    if text.chars().count() > EXPECT_ACTUAL_MAX_CHARS {
        (text.chars().take(EXPECT_ACTUAL_MAX_CHARS).collect(), true)
    } else {
        (text.to_string(), false)
    }
}

fn shown_text(actual: &mut Value, key: &str, text: &str) {
    let (shown, cut) = bounded(text);
    actual[key] = json!(shown);
    if cut {
        actual["actualTruncated"] = json!(true);
    }
}

fn string_matches(actual: &str, expected: &str, mode: MatchMode, ignore_case: bool) -> bool {
    let (actual, expected) = if ignore_case {
        (actual.to_lowercase(), expected.to_lowercase())
    } else {
        (actual.to_string(), expected.to_string())
    };
    match mode {
        MatchMode::Contains => actual.contains(&expected),
        MatchMode::Exact | MatchMode::Equals => actual == expected,
        MatchMode::Regex => compile_regex(&expected).is_ok_and(|re| re.is_match(&actual)),
    }
}

fn candidate(element: &ElementObservation) -> Value {
    let name: String = element
        .name
        .chars()
        .take(EXPECT_CANDIDATE_NAME_CHARS)
        .collect();
    let mut value = json!({"ref": element.reference, "role": element.role, "name": name});
    if let Some(frame) = &element.frame_id {
        value["frameId"] = json!(frame);
    }
    value
}

fn candidates(elements: &[ElementObservation]) -> Vec<Value> {
    elements
        .iter()
        .take(EXPECT_MAX_CANDIDATES)
        .map(candidate)
        .collect()
}

/// One attempt before `not`.
enum Raw {
    Pass(Value),
    Mismatch(Value),
    NoMatch,
    Ambiguous,
}

fn element_actual(query: &ExpectQuery, element: &ElementObservation) -> (Raw, bool) {
    let mut actual = json!({"ref": element.reference});
    if let Some(frame) = &element.frame_id {
        actual["frameId"] = json!(frame);
    }
    let sensitive = sensitive_element(element);
    let decide = |passed: bool, actual: Value| {
        if passed {
            Raw::Pass(actual)
        } else {
            Raw::Mismatch(actual)
        }
    };
    let raw = match &query.assertion {
        Assertion::Text {
            text,
            mode,
            ignore_case,
            ..
        } => {
            let observed = normalize_text(element.text.as_deref().unwrap_or_default());
            shown_text(&mut actual, "text", &observed);
            let passed = string_matches(
                &observed,
                &normalize_text(text),
                mode.unwrap_or(MatchMode::Contains),
                *ignore_case,
            );
            decide(passed, actual)
        }
        Assertion::State { state, .. } => {
            actual["visible"] = json!(element.visible);
            actual["enabled"] = json!(element.enabled);
            actual["checked"] = json!(element.checked);
            actual["focused"] = json!(element.focused);
            actual["editable"] = json!(element.editable);
            let passed = match state {
                ElementState::Visible => element.visible,
                ElementState::Hidden => !element.visible,
                ElementState::Enabled => element.enabled,
                ElementState::Disabled => !element.enabled,
                ElementState::Checked => element.checked == Some(true),
                ElementState::Unchecked => element.checked == Some(false),
                ElementState::Focused => element.focused,
                ElementState::Editable => element.editable,
            };
            decide(passed, actual)
        }
        Assertion::Value { value, mode, .. } => {
            let observed = element.value.clone().unwrap_or_default();
            if sensitive {
                actual["value"] = json!(REDACTED_VALUE);
            } else {
                shown_text(&mut actual, "value", &observed);
            }
            let passed = string_matches(&observed, value, mode.unwrap_or(MatchMode::Exact), false);
            decide(passed, actual)
        }
        Assertion::Attribute {
            name, value, mode, ..
        } => {
            actual["name"] = json!(name);
            actual["present"] = json!(element.has_attribute);
            let observed = element
                .has_attribute
                .then(|| element.attribute.clone().unwrap_or_default());
            match &observed {
                Some(_) if sensitive && name.eq_ignore_ascii_case("value") => {
                    actual["value"] = json!(REDACTED_VALUE);
                }
                Some(text) => shown_text(&mut actual, "value", text),
                None => actual["value"] = Value::Null,
            }
            let passed = match (&observed, value) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(observed), Some(expected)) => {
                    string_matches(observed, expected, mode.unwrap_or(MatchMode::Exact), false)
                }
            };
            decide(passed, actual)
        }
        _ => Raw::Mismatch(actual),
    };
    let sensitive = sensitive
        && matches!(
            &query.assertion,
            Assertion::Value { .. } | Assertion::Attribute { .. }
        );
    (raw, sensitive)
}

fn finish(
    query: &ExpectQuery,
    raw: Raw,
    observation: &ExpectObservation,
    sensitive: bool,
    lenient: bool,
) -> ExpectOutcome {
    let fail = |reason, actual, candidates| ExpectOutcome {
        passed: false,
        reason: Some(reason),
        actual,
        candidates,
        sensitive,
    };
    let pass = |actual| ExpectOutcome {
        passed: true,
        reason: None,
        actual,
        candidates: Vec::new(),
        sensitive,
    };
    let count = json!({"count": observation.total});
    match (raw, query.not) {
        (Raw::Pass(actual), false) | (Raw::Mismatch(actual), true) => pass(actual),
        (Raw::Pass(actual), true) | (Raw::Mismatch(actual), false) => {
            fail(ExpectReason::Mismatch, actual, Vec::new())
        }
        (Raw::NoMatch, _) => fail(ExpectReason::NoMatch, count, candidates(&observation.near)),
        (Raw::Ambiguous, true) if lenient => pass(count),
        (Raw::Ambiguous, _) => fail(
            ExpectReason::Ambiguous,
            count,
            candidates(&observation.matches),
        ),
    }
}

/// Decide one attempt from its observation.
pub fn compare(query: &ExpectQuery, observation: &ExpectObservation) -> ExpectOutcome {
    match &query.assertion {
        Assertion::Text {
            text,
            mode,
            ignore_case,
            locator: None,
        } => {
            let page = normalize_text(observation.page_text.as_deref().unwrap_or_default());
            let mut actual = json!({});
            shown_text(&mut actual, "text", &page);
            if observation.page_text_truncated {
                actual["pageTextTruncated"] = json!(true);
            }
            let passed = string_matches(
                &page,
                &normalize_text(text),
                mode.unwrap_or(MatchMode::Contains),
                *ignore_case,
            );
            let raw = if passed {
                Raw::Pass(actual)
            } else {
                Raw::Mismatch(actual)
            };
            finish(query, raw, observation, false, false)
        }
        Assertion::Url { url, mode } => {
            let actual = json!({"url": redact_display_url(&observation.url)});
            let passed = string_matches(
                &observation.url,
                url,
                mode.unwrap_or(MatchMode::Contains),
                false,
            );
            let raw = if passed {
                Raw::Pass(actual)
            } else {
                Raw::Mismatch(actual)
            };
            finish(query, raw, observation, false, false)
        }
        Assertion::Title { title, mode } => {
            let mut actual = json!({});
            shown_text(&mut actual, "title", &observation.title);
            let passed = string_matches(
                &observation.title,
                title,
                mode.unwrap_or(MatchMode::Contains),
                false,
            );
            let raw = if passed {
                Raw::Pass(actual)
            } else {
                Raw::Mismatch(actual)
            };
            finish(query, raw, observation, false, false)
        }
        Assertion::Count {
            equals, min, max, ..
        } => {
            let total = observation.total;
            let passed = equals.is_none_or(|n| total == n)
                && min.is_none_or(|n| total >= n)
                && max.is_none_or(|n| total <= n);
            let actual = json!({"count": total});
            let raw = if passed {
                Raw::Pass(actual)
            } else {
                Raw::Mismatch(actual)
            };
            finish(query, raw, observation, false, true)
        }
        Assertion::Screenshot { .. } => ExpectOutcome {
            passed: false,
            reason: Some(ExpectReason::Mismatch),
            actual: Value::Null,
            candidates: Vec::new(),
            sensitive: false,
        },
        _ => {
            let hidden = matches!(
                query.assertion,
                Assertion::State {
                    state: ElementState::Hidden,
                    ..
                }
            );
            match observation.total {
                0 if hidden && !query.not => finish(
                    query,
                    Raw::Pass(json!({"count": 0})),
                    observation,
                    false,
                    true,
                ),
                0 => finish(query, Raw::NoMatch, observation, false, hidden),
                1 if !observation.matches.is_empty() => {
                    let (raw, sensitive) = element_actual(query, &observation.matches[0]);
                    finish(query, raw, observation, sensitive, hidden)
                }
                1 => finish(query, Raw::NoMatch, observation, false, hidden),
                _ => finish(query, Raw::Ambiguous, observation, false, hidden),
            }
        }
    }
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

fn compare_phrase(expected: &str, mode: MatchMode, ignore_case: bool) -> String {
    let phrase = match mode {
        MatchMode::Contains => format!("to contain {}", quoted(expected)),
        MatchMode::Exact | MatchMode::Equals => format!("to equal {}", quoted(expected)),
        MatchMode::Regex => format!("to match /{expected}/"),
    };
    if ignore_case {
        format!("{phrase} (ignoring case)")
    } else {
        phrase
    }
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// `(subject, "to …")` of the failure message.
fn subject_and_verb(query: &ExpectQuery, sensitive: bool) -> (String, String) {
    let shown = |value: &str| {
        if sensitive {
            REDACTED_VALUE.to_string()
        } else {
            value.to_string()
        }
    };
    match &query.assertion {
        Assertion::Text {
            text,
            mode,
            ignore_case,
            locator,
        } => (
            match locator {
                Some(locator) => format!("text of {}", locator.describe()),
                None => "page text".to_string(),
            },
            compare_phrase(
                &normalize_text(text),
                mode.unwrap_or(MatchMode::Contains),
                *ignore_case,
            ),
        ),
        Assertion::Url { url, mode } => (
            "URL".to_string(),
            compare_phrase(url, mode.unwrap_or(MatchMode::Contains), false),
        ),
        Assertion::Title { title, mode } => (
            "title".to_string(),
            compare_phrase(title, mode.unwrap_or(MatchMode::Contains), false),
        ),
        Assertion::Count {
            locator,
            equals,
            min,
            max,
        } => (
            format!("count of {}", locator.describe()),
            match (equals, min, max) {
                (Some(n), _, _) => format!("to be {n}"),
                (_, Some(a), Some(b)) => format!("to be between {a} and {b}"),
                (_, Some(a), None) => format!("to be at least {a}"),
                (_, None, Some(b)) => format!("to be at most {b}"),
                _ => "to be counted".to_string(),
            },
        ),
        Assertion::State { locator, state } => {
            (locator.describe(), format!("to be {}", state.as_str()))
        }
        Assertion::Value {
            locator,
            value,
            mode,
        } => (
            format!("value of {}", locator.describe()),
            compare_phrase(&shown(value), mode.unwrap_or(MatchMode::Exact), false),
        ),
        Assertion::Attribute {
            locator,
            name,
            value,
            mode,
        } => (
            format!("attribute {} of {}", quoted(name), locator.describe()),
            match value {
                Some(value) => {
                    let value = if name.eq_ignore_ascii_case("value") {
                        shown(value)
                    } else {
                        value.clone()
                    };
                    compare_phrase(&value, mode.unwrap_or(MatchMode::Exact), false)
                }
                None => "to exist".to_string(),
            },
        ),
        Assertion::Screenshot { baseline, .. } => (
            "screenshot".to_string(),
            format!("to match baseline {}", quoted(baseline)),
        ),
    }
}

fn state_word(state: ElementState, actual: &Value) -> String {
    let flag = |key: &str| actual[key].as_bool().unwrap_or(false);
    match state {
        ElementState::Visible | ElementState::Hidden => {
            if flag("visible") { "visible" } else { "hidden" }.into()
        }
        ElementState::Enabled | ElementState::Disabled => if flag("enabled") {
            "enabled"
        } else {
            "disabled"
        }
        .into(),
        ElementState::Checked | ElementState::Unchecked => match actual["checked"].as_bool() {
            Some(true) => "checked".into(),
            Some(false) => "unchecked".into(),
            None => "not checkable".into(),
        },
        ElementState::Focused => if flag("focused") {
            "focused"
        } else {
            "not focused"
        }
        .into(),
        ElementState::Editable => if flag("editable") {
            "editable"
        } else {
            "not editable"
        }
        .into(),
    }
}

fn mismatch_suffix(query: &ExpectQuery, actual: &Value) -> String {
    let text = |key: &str| quoted(actual[key].as_str().unwrap_or_default());
    match &query.assertion {
        Assertion::Text { .. } => format!("; actual {}", text("text")),
        Assertion::Url { .. } => format!("; actual {}", text("url")),
        Assertion::Title { .. } => format!("; actual {}", text("title")),
        Assertion::Count { .. } => format!("; actual {}", actual["count"]),
        Assertion::State { state, .. } if actual.get("ref").is_some() => {
            format!("; actual {}", state_word(*state, actual))
        }
        Assertion::State { .. } => format!("; actual count {}", actual["count"]),
        Assertion::Value { .. } => format!("; actual {}", text("value")),
        Assertion::Attribute { .. } if actual["present"] == json!(false) => {
            "; attribute is absent".to_string()
        }
        Assertion::Attribute { .. } => format!("; actual {}", text("value")),
        Assertion::Screenshot { .. } => {
            let ratio = actual["diffRatio"].as_f64().unwrap_or(0.0) * 100.0;
            format!(
                "; {} pixels differ ({ratio:.3} %)",
                actual["diffPixels"].as_u64().unwrap_or(0)
            )
        }
    }
}

/// Deterministic failure message for an outcome.
pub fn expect_failure_message(query: &ExpectQuery, outcome: &ExpectOutcome) -> String {
    let (subject, verb) = subject_and_verb(query, outcome.sensitive);
    let not = if query.not { "not " } else { "" };
    let locator = query.locator().map(Locator::describe).unwrap_or_default();
    let actual = &outcome.actual;
    let suffix = match outcome.reason {
        None => String::new(),
        Some(ExpectReason::Mismatch) => mismatch_suffix(query, actual),
        Some(ExpectReason::NoMatch) => format!("; no element matches {locator}"),
        Some(ExpectReason::Ambiguous) => {
            format!("; {} elements match {locator}", actual["count"])
        }
        Some(ExpectReason::SizeMismatch) => format!(
            "; actual {}x{}, baseline {}x{}",
            actual["width"], actual["height"], actual["baselineWidth"], actual["baselineHeight"]
        ),
        Some(ExpectReason::EnvironmentMismatch) => format!(
            "; baseline DPR {}, current DPR {}",
            number(actual["baselineDpr"].as_f64().unwrap_or(1.0)),
            number(actual["dpr"].as_f64().unwrap_or(1.0))
        ),
    };
    format!("expected {subject} {not}{verb}{suffix}")
}

/// Successful result.
pub fn expect_success(
    query: &ExpectQuery,
    outcome: &ExpectOutcome,
    attempts: u32,
    elapsed_ms: u64,
    navigation_id: u64,
) -> Value {
    json!({
        "passed": true,
        "kind": query.kind_name(),
        "not": query.not,
        "expected": query.expected_json(outcome.sensitive),
        "actual": outcome.actual,
        "attempts": attempts,
        "elapsedMs": elapsed_ms,
        "navigationId": navigation_id,
    })
}

/// `EXPECT_FAILED` with `details` (`reason`, `expected`, `actual`, candidates…).
pub fn expect_failure(
    query: &ExpectQuery,
    outcome: &ExpectOutcome,
    attempts: u32,
    elapsed_ms: u64,
    navigation_id: u64,
    last_probe: Option<&str>,
) -> CommandError {
    let mut message = expect_failure_message(query, outcome);
    if let Some(last) = last_probe {
        message.push_str(&format!("; last probe: {last}"));
    }
    let mut details = json!({
        "kind": query.kind_name(),
        "not": query.not,
        "reason": outcome.reason.unwrap_or(ExpectReason::Mismatch).as_str(),
        "expected": query.expected_json(outcome.sensitive),
        "actual": outcome.actual,
        "attempts": attempts,
        "elapsedMs": elapsed_ms,
        "navigationId": navigation_id,
    });
    if !outcome.candidates.is_empty() {
        details["candidates"] = json!(outcome.candidates);
    }
    if let Some(last) = last_probe {
        details["lastProbeError"] = json!(last);
    }
    CommandError::new("EXPECT_FAILED", message).with_details(details)
}

/// Spec 023 R13: the `data.assertion` evidence entry of an `expect` result or failure:
/// `{passed, kind, not, reason?, expected, actual}` (already redacted). `None` for errors
/// other than `EXPECT_FAILED` (validation, cancellation…), which only keep their code.
pub fn expect_evidence_assertion(result: Result<&Value, &CommandError>) -> Option<Value> {
    let source = match result {
        Ok(value) if value.get("passed").is_some() => value,
        Err(error) if error.code == "EXPECT_FAILED" => error.details.as_ref()?,
        _ => return None,
    };
    let mut assertion = json!({
        "passed": result.is_ok(),
        "kind": source["kind"],
        "not": source["not"],
        "expected": source["expected"],
        "actual": source["actual"],
    });
    if let Some(reason) = source.get("reason") {
        assertion["reason"] = reason.clone();
    }
    // Spec 044-A: the report attaches the reference image of a visual assertion.
    if let Some(path) = source.get("baselinePath").filter(|p| p.is_string())
        && assertion["expected"].is_object()
    {
        assertion["expected"]["baselinePath"] = path.clone();
    }
    Some(assertion)
}

/// `capabilities.expect`.
pub fn expect_capability() -> Value {
    json!({
        "kinds": EXPECT_KINDS,
        "states": EXPECT_STATES,
        "locators": LOCATOR_STRATEGIES,
        "crossOriginFrames": "opt-in",
        "match": ["contains", "exact", "equals", "regex"],
        "not": true,
        "defaultTimeoutMs": DEFAULT_TIMEOUT_MS,
        "maxTimeoutMs": MAX_TIMEOUT_MS,
        "pollMs": {"min": EXPECT_MIN_POLL_MS, "max": EXPECT_MAX_POLL_MS, "default": DEFAULT_POLL_MS},
        "lease": "updateBaseline only",
        "visual": {
            "modes": ["viewport", "element", "clip"],
            "baselines": "<baselines>/<name>.png",
            "baselinesDefault": "<screenshots>/baselines",
            "baselinesConfig": "artifacts setDirs baselines | --baselines-dir | NAUTAZ_BASELINES_DIR",
            "diffs": "<screenshots>/diffs",
            "diffsRetention": "artifacts prune (baselines never)",
            "distance": "yiq",
            "defaultThreshold": EXPECT_DEFAULT_THRESHOLD,
            "minPollMs": EXPECT_VISUAL_MIN_POLL_MS,
            "maxMasks": EXPECT_MAX_MASKS,
            "antialiasDetection": true,
            "ignoreAntialiasingDefault": EXPECT_DEFAULT_IGNORE_ANTIALIASING,
        },
    })
}

/// What one visual attempt found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VisualCheck {
    /// The reference was captured with another device pixel ratio.
    Environment {
        baseline_dpr: f64,
        current_dpr: f64,
    },
    Compared(VisualCompare),
}

/// Decide one visual attempt (`kind:"screenshot"`).
pub fn visual_outcome(query: &ExpectQuery, check: &VisualCheck) -> ExpectOutcome {
    let fail = |reason, actual| ExpectOutcome {
        passed: false,
        reason: Some(reason),
        actual,
        candidates: Vec::new(),
        sensitive: false,
    };
    match check {
        VisualCheck::Environment {
            baseline_dpr,
            current_dpr,
        } => fail(
            ExpectReason::EnvironmentMismatch,
            json!({"dpr": current_dpr, "baselineDpr": baseline_dpr}),
        ),
        VisualCheck::Compared(VisualCompare::SizeMismatch { actual, baseline }) => fail(
            ExpectReason::SizeMismatch,
            json!({"width": actual.0, "height": actual.1,
                   "baselineWidth": baseline.0, "baselineHeight": baseline.1}),
        ),
        VisualCheck::Compared(VisualCompare::Compared(diff)) => {
            let (max_pixels, max_ratio) = match &query.assertion {
                Assertion::Screenshot {
                    max_diff_pixels,
                    max_diff_ratio,
                    ..
                } => (*max_diff_pixels, *max_diff_ratio),
                _ => (None, None),
            };
            let actual = json!({
                "diffPixels": diff.diff_pixels,
                "diffRatio": (diff.ratio() * 1e6).round() / 1e6,
                "width": diff.width,
                "height": diff.height,
                "maskedPixels": diff.masked_pixels,
                "antialiasedPixels": diff.antialiased_pixels,
            });
            if diff_passes(diff, max_pixels, max_ratio) {
                ExpectOutcome {
                    passed: true,
                    reason: None,
                    actual,
                    candidates: Vec::new(),
                    sensitive: false,
                }
            } else {
                fail(ExpectReason::Mismatch, actual)
            }
        }
    }
}

/// Spec 041: an `assert` that does not parse says which fields its `kind` takes and the
/// `match` modes, instead of serde's bare "unknown field".
fn deserialize_assertion<'de, D>(deserializer: D) -> Result<Assertion, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    serde_json::from_value::<Assertion>(value.clone())
        .map_err(|error| serde::de::Error::custom(assertion_error_hint(&value, &error.to_string())))
}

/// Fields of each assertion kind (besides `kind`).
pub const EXPECT_KIND_FIELDS: [(&str, &str); 8] = [
    ("text", "text, match, ignoreCase, locator"),
    ("url", "url, match"),
    ("title", "title, match"),
    ("count", "locator, equals, min, max"),
    ("state", "locator, state"),
    ("value", "locator, value, match"),
    ("attribute", "locator, name, value, match"),
    (
        "screenshot",
        "baseline, mode, ref, revision, clip, threshold, maxDiffPixels, maxDiffRatio, mask, updateBaseline, ignoreAntialiasing",
    ),
];

/// The serde message plus the valid fields of the assertion's `kind` (or the kinds).
pub fn assertion_error_hint(value: &Value, error: &str) -> String {
    let kind = value.get("kind").and_then(Value::as_str);
    let Some((kind, fields)) = kind.and_then(|kind| {
        EXPECT_KIND_FIELDS
            .iter()
            .find(|(name, _)| *name == kind)
            .copied()
    }) else {
        let kinds: Vec<&str> = EXPECT_KIND_FIELDS.iter().map(|(name, _)| *name).collect();
        return format!("assert: {error}; kind is one of {}", kinds.join(", "));
    };
    let example = match kind {
        "url" => r#"; e.g. {"kind":"url","url":"/universes","match":"contains"}"#,
        "title" => r#"; e.g. {"kind":"title","title":"Inicio","match":"contains"}"#,
        "text" => r#"; e.g. {"kind":"text","text":"Guardado","match":"contains"}"#,
        _ => "",
    };
    let modes = if fields.contains("match") {
        "; match: contains, exact, equals, regex"
    } else {
        ""
    };
    format!("assert: {error}; {kind} takes {fields}{modes}{example}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s041_expect_unknown_field_lists_the_kind_fields_and_match_modes() {
        let error = serde_json::from_value::<ExpectQuery>(
            json!({"space":"s","assert":{"kind":"url","contains":"/universes"}}),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("contains"), "{error}");
        assert!(error.contains("url takes url, match"), "{error}");
        assert!(
            error.contains("match: contains, exact, equals, regex"),
            "{error}"
        );
        assert!(error.contains(r#"{"kind":"url","url":"#), "{error}");
        let error = serde_json::from_value::<ExpectQuery>(
            json!({"space":"s","assert":{"kind":"href","url":"x"}}),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("text, url, title, count, state, value, attribute, screenshot"),
            "{error}"
        );
        // Through the request envelope too (the daemon parses `Request`).
        let error = serde_json::from_value::<Request>(json!({
            "id":"1","method":"expect","params":{"space":"s","assert":{"kind":"title","contains":"x"}}
        }))
        .unwrap_err()
        .to_string();
        assert!(error.contains("title takes title, match"), "{error}");
        serde_json::from_value::<ExpectQuery>(
            json!({"space":"s","assert":{"kind":"url","url":"/u","match":"contains"}}),
        )
        .expect("valid assertion still parses");
    }
    use std::collections::BTreeMap;

    fn query(value: Value) -> Result<ExpectQuery, CommandError> {
        let query: ExpectQuery = serde_json::from_value(value)
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        Command::Expect(Box::new(query.clone())).validate()?;
        Ok(query)
    }

    fn q(value: Value) -> ExpectQuery {
        query(value).unwrap()
    }

    fn element(reference: &str) -> ElementObservation {
        ElementObservation {
            reference: reference.into(),
            tag: "input".into(),
            role: "textbox".into(),
            name: "Ciudad".into(),
            visible: true,
            enabled: true,
            editable: true,
            ..Default::default()
        }
    }

    fn with(matches: Vec<ElementObservation>) -> ExpectObservation {
        ExpectObservation {
            total: matches.len() as u32,
            matches,
            ..Default::default()
        }
    }

    #[test]
    fn s023_r1_rejects_unknown_kind_and_extra_fields() {
        for bad in [
            json!({"space":"s","assert":{"kind":"color","text":"x"}}),
            json!({"space":"s","assert":{"kind":"text","text":"x","extra":1}}),
            json!({"space":"s","assert":{"kind":"text","text":"x"},"extra":1}),
            json!({"space":"s","assert":{"kind":"state","locator":{"role":"button"},"state":"pressed"}}),
            json!({"space":"s","assert":{"kind":"text","text":"x"},"timeoutMs":30_001}),
            json!({"space":"s","assert":{"kind":"text","text":"x"},"pollMs":9}),
            json!({"space":"s","assert":{"kind":"text","text":"x"},"pollMs":1_001}),
            json!({"space":"s","assert":{"kind":"text","text":"   "}}),
            json!({"space":"s","assert":{"kind":"text","text":"x".repeat(2_001)}}),
            json!({"space":"s","assert":{"kind":"text","text":"x","match":"regex"}}),
            json!({"space":"s","assert":{"kind":"url","url":"x","ignoreCase":true}}),
            json!({"space":"s","assert":{"kind":"value","locator":{"ref":"r1"},"value":"x","match":"weird"}}),
            json!({"assert":{"kind":"text","text":"x"}}),
            json!({"space":"s","assert":{"kind":"text","text":"x"},"as":"v"}),
        ] {
            assert!(query(bad.clone()).is_err(), "{bad}");
        }
        for good in [
            json!({"space":"s","assert":{"kind":"text","text":"Hola"}}),
            json!({"space":"s","assert":{"kind":"text","text":"Hola","match":"exact","ignoreCase":true,"locator":{"selector":"h1"}}}),
            json!({"space":"s","assert":{"kind":"url","url":"/done","match":"equals"},"timeoutMs":0}),
            json!({"space":"s","assert":{"kind":"title","title":"^Pedido \\d+$","match":"regex"},"not":true}),
            json!({"space":"s","assert":{"kind":"state","locator":{"role":"button","name":"Enviar"},"state":"enabled"},"pollMs":10}),
            json!({"space":"s","assert":{"kind":"value","locator":{"ref":"r31"},"value":"Madrid"}}),
            json!({"space":"s","assert":{"kind":"attribute","locator":{"selector":"a"},"name":"href"}}),
        ] {
            assert!(query(good.clone()).is_ok(), "{good}");
        }
    }

    #[test]
    fn s023_r1_count_requires_a_bound_and_min_le_max() {
        let count = |extra: Value| {
            let mut value =
                json!({"space":"s","assert":{"kind":"count","locator":{"selector":"li"}}});
            for (key, item) in extra.as_object().unwrap() {
                value["assert"][key] = item.clone();
            }
            query(value)
        };
        assert!(count(json!({})).is_err());
        assert!(count(json!({"min":3,"max":2})).is_err());
        assert!(count(json!({"equals":2,"min":1})).is_err());
        assert!(count(json!({"equals":0})).is_ok());
        assert!(count(json!({"min":1})).is_ok());
        assert!(count(json!({"min":1,"max":1})).is_ok());
        assert!(count(json!({"max":5})).is_ok());
    }

    #[test]
    fn s023_r1_regex_is_validated_and_bounded() {
        let url = |pattern: &str| {
            query(json!({"space":"s","assert":{"kind":"url","url":pattern,"match":"regex"}}))
        };
        assert!(url("^https://x\\.test/(a|b)$").is_ok());
        assert!(url("(unclosed").is_err());
        assert!(url(&"a".repeat(1_001)).is_err());
        assert!(
            query(json!({"space":"s","assert":{"kind":"value","locator":{"ref":"r1"},"value":"[","match":"regex"}}))
                .is_err()
        );
        assert!(
            query(json!({"space":"s","assert":{"kind":"attribute","locator":{"ref":"r1"},"name":"href","match":"regex"}}))
                .is_err(),
            "match without value"
        );
    }

    #[test]
    fn s023_text_contains_exact_ignore_case_matrix() {
        let page = |text: &str| ExpectObservation {
            page_text: Some(text.into()),
            ..Default::default()
        };
        let cases = [
            (
                "contains",
                false,
                "Pedido  confirmado",
                "Su pedido\u{a0}confirmado hoy",
                false,
            ),
            (
                "contains",
                true,
                "Pedido confirmado",
                "Su pedido confirmado hoy",
                true,
            ),
            (
                "contains",
                false,
                "pedido confirmado",
                "Su pedido\n confirmado hoy",
                true,
            ),
            (
                "exact",
                false,
                "Su pedido confirmado",
                " Su pedido   confirmado ",
                true,
            ),
            ("exact", false, "pedido", "Su pedido", false),
            ("exact", true, "SU PEDIDO", "su pedido", true),
        ];
        for (mode, ignore_case, expected, actual, passes) in cases {
            let query = q(
                json!({"space":"s","assert":{"kind":"text","text":expected,"match":mode,"ignoreCase":ignore_case}}),
            );
            let outcome = compare(&query, &page(actual));
            assert_eq!(
                outcome.passed, passes,
                "{mode} {ignore_case} {expected:?} in {actual:?}"
            );
        }
    }

    #[test]
    fn s023_r5_not_truth_table() {
        let value = |not: bool| {
            q(
                json!({"space":"s","assert":{"kind":"value","locator":{"role":"textbox","name":"Ciudad"},"value":"Madrid"},"not":not}),
            )
        };
        let mut madrid = element("r31");
        madrid.value = Some("Madrid".into());
        let mut other = element("r32");
        other.value = Some("Lima".into());
        let rows = [
            // (observation, not, passed, reason)
            (with(vec![madrid.clone()]), false, true, None),
            (
                with(vec![madrid.clone()]),
                true,
                false,
                Some(ExpectReason::Mismatch),
            ),
            (
                with(vec![other.clone()]),
                false,
                false,
                Some(ExpectReason::Mismatch),
            ),
            (with(vec![other.clone()]), true, true, None),
            (with(vec![]), false, false, Some(ExpectReason::NoMatch)),
            (with(vec![]), true, false, Some(ExpectReason::NoMatch)),
            (
                with(vec![madrid.clone(), other.clone()]),
                false,
                false,
                Some(ExpectReason::Ambiguous),
            ),
            (
                with(vec![madrid.clone(), other.clone()]),
                true,
                false,
                Some(ExpectReason::Ambiguous),
            ),
        ];
        for (index, (observation, not, passed, reason)) in rows.into_iter().enumerate() {
            let outcome = compare(&value(not), &observation);
            assert_eq!(outcome.passed, passed, "row {index}");
            assert_eq!(outcome.reason, reason, "row {index}");
        }
        // hidden and count: zero matches is a real answer, so `not` can pass on it.
        let hidden = |not: bool| {
            q(
                json!({"space":"s","assert":{"kind":"state","locator":{"selector":"#toast"},"state":"hidden"},"not":not}),
            )
        };
        assert!(compare(&hidden(false), &with(vec![])).passed);
        let outcome = compare(&hidden(true), &with(vec![]));
        assert!(!outcome.passed);
        assert_eq!(outcome.reason, Some(ExpectReason::NoMatch));
        let two = with(vec![element("r1"), element("r2")]);
        assert!(!compare(&hidden(false), &two).passed);
        assert!(
            compare(&hidden(true), &two).passed,
            "two visible: not hidden"
        );
        let count = |not: bool| {
            q(
                json!({"space":"s","assert":{"kind":"count","locator":{"selector":"li"},"equals":0},"not":not}),
            )
        };
        assert!(compare(&count(false), &with(vec![])).passed);
        assert!(!compare(&count(true), &with(vec![])).passed);
        assert!(compare(&count(true), &with(vec![element("r1")])).passed);
    }

    #[test]
    fn s023_r4_unique_match_reports_ambiguous_with_five_candidates() {
        let query = q(
            json!({"space":"s","assert":{"kind":"state","locator":{"role":"button","name":"Enviar"},"state":"enabled"}}),
        );
        let mut observation = with((1..=6).map(|n| element(&format!("r{n}"))).collect());
        observation.total = 9;
        observation.matches[0].name = "x".repeat(120);
        let outcome = compare(&query, &observation);
        assert!(!outcome.passed);
        assert_eq!(outcome.reason, Some(ExpectReason::Ambiguous));
        assert_eq!(outcome.candidates.len(), 5);
        assert_eq!(outcome.candidates[0]["ref"], "r1");
        assert_eq!(outcome.candidates[0]["role"], "textbox");
        assert_eq!(
            outcome.candidates[0]["name"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            80
        );
        assert_eq!(outcome.actual["count"], 9);
        // noMatch lists nearby elements (same role) as candidates.
        let observation = ExpectObservation {
            near: vec![element("r7")],
            ..Default::default()
        };
        let outcome = compare(&query, &observation);
        assert_eq!(outcome.reason, Some(ExpectReason::NoMatch));
        assert_eq!(
            outcome.candidates,
            vec![json!({"ref":"r7","role":"textbox","name":"Ciudad"})]
        );
    }

    #[test]
    fn s023_hidden_passes_with_zero_matches() {
        let hidden = q(
            json!({"space":"s","assert":{"kind":"state","locator":{"text":"Cargando"},"state":"hidden"}}),
        );
        let outcome = compare(&hidden, &with(vec![]));
        assert!(outcome.passed);
        assert_eq!(outcome.actual["count"], 0);
        // A ref to an element that is in the DOM but not visible is hidden too.
        let by_ref = q(
            json!({"space":"s","assert":{"kind":"state","locator":{"ref":"r4"},"state":"hidden"}}),
        );
        let mut invisible = element("r4");
        invisible.visible = false;
        assert!(compare(&by_ref, &with(vec![invisible])).passed);
        assert!(!compare(&by_ref, &with(vec![element("r4")])).passed);
    }

    #[test]
    fn s023_r6_state_from_observation() {
        let state = |name: &str| {
            q(json!({"space":"s","assert":{"kind":"state","locator":{"ref":"r1"},"state":name}}))
        };
        let base = element("r1");
        let mut disabled = element("r1");
        disabled.enabled = false;
        disabled.editable = false;
        let mut checked = element("r1");
        checked.checked = Some(true);
        let mut unchecked = element("r1");
        unchecked.checked = Some(false);
        let mut focused = element("r1");
        focused.focused = true;
        let mut invisible = element("r1");
        invisible.visible = false;
        let table = [
            ("visible", &base, true),
            ("visible", &invisible, false),
            ("hidden", &invisible, true),
            ("enabled", &base, true),
            ("enabled", &disabled, false),
            ("disabled", &disabled, true),
            ("disabled", &base, false),
            ("checked", &checked, true),
            ("checked", &unchecked, false),
            ("checked", &base, false),
            ("unchecked", &unchecked, true),
            ("unchecked", &checked, false),
            ("unchecked", &base, false),
            ("focused", &focused, true),
            ("focused", &base, false),
            ("editable", &base, true),
            ("editable", &disabled, false),
        ];
        for (name, observed, passes) in table {
            let outcome = compare(&state(name), &with(vec![observed.clone()]));
            assert_eq!(outcome.passed, passes, "{name} on {observed:?}");
        }
        let outcome = compare(&state("enabled"), &with(vec![disabled]));
        assert_eq!(outcome.actual["enabled"], false);
        assert_eq!(outcome.actual["ref"], "r1");
    }

    #[test]
    fn s023_r8_url_title_match_modes() {
        let observation = ExpectObservation {
            url: "https://shop.test/checkout/done?token=abc#k=v".into(),
            title: "Pedido 42 — Tienda".into(),
            ..Default::default()
        };
        let cases = [
            (json!({"kind":"url","url":"/checkout/done"}), true),
            (
                json!({"kind":"url","url":"/checkout/done","match":"equals"}),
                false,
            ),
            (
                json!({"kind":"url","url":"https://shop.test/checkout/done?token=abc#k=v","match":"equals"}),
                true,
            ),
            (
                json!({"kind":"url","url":"^https://shop\\.test/checkout/[a-z]+","match":"regex"}),
                true,
            ),
            (json!({"kind":"title","title":"Pedido 42"}), true),
            (json!({"kind":"title","title":"pedido 42"}), false),
            (
                json!({"kind":"title","title":"Pedido 42 — Tienda","match":"exact"}),
                true,
            ),
            (
                json!({"kind":"title","title":"^Pedido \\d+","match":"regex"}),
                true,
            ),
        ];
        for (assertion, passes) in cases {
            let query = q(json!({"space":"s","assert":assertion.clone()}));
            assert_eq!(compare(&query, &observation).passed, passes, "{assertion}");
        }
        let query = q(json!({"space":"s","assert":{"kind":"url","url":"/nope"}}));
        let outcome = compare(&query, &observation);
        let shown = outcome.actual["url"].as_str().unwrap();
        assert!(!shown.contains("abc"), "{shown}");
        assert!(shown.starts_with("https://shop.test/checkout/done"));
    }

    #[test]
    fn s023_r9_sensitive_actual_and_expected_are_redacted_without_length() {
        let query = q(
            json!({"space":"s","assert":{"kind":"value","locator":{"ref":"r5"},"value":"hunter22"}}),
        );
        let mut field = element("r5");
        field.sensitive = true;
        field.value = Some("hunter2".into());
        let outcome = compare(&query, &with(vec![field.clone()]));
        assert!(!outcome.passed);
        assert!(outcome.sensitive);
        assert_eq!(outcome.actual["value"], "[redacted]");
        assert!(outcome.actual.get("valueLength").is_none());
        assert!(outcome.actual.get("actualTruncated").is_none());
        let error = expect_failure(&query, &outcome, 3, 120, 1, None);
        let wire = serde_json::to_string(&error).unwrap();
        assert!(!wire.contains("hunter2"), "{wire}");
        assert_eq!(
            error.details.as_ref().unwrap()["expected"]["value"],
            "[redacted]"
        );
        // The host heuristic flags fields by name/role too (probe flag missing).
        let mut hinted = element("r6");
        hinted.name = "Password".into();
        hinted.value = Some("hunter22".into());
        let query = q(
            json!({"space":"s","assert":{"kind":"value","locator":{"ref":"r6"},"value":"hunter22"}}),
        );
        let outcome = compare(&query, &with(vec![hinted]));
        assert!(outcome.passed);
        let result = expect_success(&query, &outcome, 1, 5, 1);
        let wire = result.to_string();
        assert!(!wire.contains("hunter22"), "{wire}");
        // The value attribute of a sensitive field is redacted as well.
        let attribute = q(
            json!({"space":"s","assert":{"kind":"attribute","locator":{"ref":"r5"},"name":"value","value":"x"}}),
        );
        field.has_attribute = true;
        field.attribute = Some("hunter2".into());
        let outcome = compare(&attribute, &with(vec![field]));
        assert_eq!(outcome.actual["value"], "[redacted]");
    }

    #[test]
    fn s023_actual_text_truncated_at_200_with_flag() {
        let query = q(json!({"space":"s","assert":{"kind":"text","text":"zzz"}}));
        let long = "a".repeat(450);
        let outcome = compare(
            &query,
            &ExpectObservation {
                page_text: Some(long),
                ..Default::default()
            },
        );
        assert!(!outcome.passed);
        assert_eq!(
            outcome.actual["text"].as_str().unwrap().chars().count(),
            200
        );
        assert_eq!(outcome.actual["actualTruncated"], true);
        let short = compare(
            &query,
            &ExpectObservation {
                page_text: Some("abc".into()),
                page_text_truncated: true,
                ..Default::default()
            },
        );
        assert!(short.actual.get("actualTruncated").is_none());
        assert_eq!(short.actual["pageTextTruncated"], true);
        let value =
            q(json!({"space":"s","assert":{"kind":"value","locator":{"ref":"r1"},"value":"x"}}));
        let mut field = element("r1");
        field.value = Some("é".repeat(300));
        let outcome = compare(&value, &with(vec![field]));
        assert_eq!(
            outcome.actual["value"].as_str().unwrap().chars().count(),
            200
        );
        assert_eq!(outcome.actual["actualTruncated"], true);
    }

    #[test]
    fn s023_failure_message_is_stable() {
        let query = q(
            json!({"space":"s","assert":{"kind":"value","locator":{"role":"textbox","name":"Ciudad"},"value":"Madrid"}}),
        );
        let mut field = element("r31");
        field.value = Some("Madri".into());
        let outcome = compare(&query, &with(vec![field]));
        let message = expect_failure_message(&query, &outcome);
        assert_eq!(
            message,
            "expected value of {role:textbox,name:Ciudad} to equal \"Madrid\"; actual \"Madri\""
        );
        assert_eq!(message, expect_failure_message(&query, &outcome));
        let error = expect_failure(&query, &outcome, 50, 5004, 4, None);
        assert_eq!(error.code, "EXPECT_FAILED");
        assert_eq!(error.message, message);
        let details = error.details.unwrap();
        assert_eq!(details["kind"], "value");
        assert_eq!(details["not"], false);
        assert_eq!(details["reason"], "mismatch");
        assert_eq!(
            details["expected"],
            json!({"locator":{"role":"textbox","name":"Ciudad"},"value":"Madrid","match":"exact"})
        );
        assert_eq!(details["actual"], json!({"value":"Madri","ref":"r31"}));
        assert_eq!(details["attempts"], 50);
        assert_eq!(details["elapsedMs"], 5004);
        assert_eq!(details["navigationId"], 4);
        let not = q(
            json!({"space":"s","assert":{"kind":"state","locator":{"selector":"#go"},"state":"enabled"},"not":true}),
        );
        let outcome = compare(&not, &with(vec![]));
        assert_eq!(
            expect_failure_message(&not, &outcome),
            "expected {selector:#go} not to be enabled; no element matches {selector:#go}"
        );
        let count = q(
            json!({"space":"s","assert":{"kind":"count","locator":{"selector":"li"},"min":1,"max":3}}),
        );
        let outcome = compare(
            &count,
            &ExpectObservation {
                total: 5,
                ..Default::default()
            },
        );
        assert_eq!(
            expect_failure_message(&count, &outcome),
            "expected count of {selector:li} to be between 1 and 3; actual 5"
        );
        let ambiguous = q(
            json!({"space":"s","assert":{"kind":"state","locator":{"role":"button","name":"Enviar"},"state":"visible"}}),
        );
        let outcome = compare(&ambiguous, &with(vec![element("r1"), element("r2")]));
        assert_eq!(
            expect_failure_message(&ambiguous, &outcome),
            "expected {role:button,name:Enviar} to be visible; 2 elements match {role:button,name:Enviar}"
        );
        let error = expect_failure(&ambiguous, &outcome, 1, 0, 1, Some("probe timeout"));
        assert!(
            error.message.ends_with("; last probe: probe timeout"),
            "{}",
            error.message
        );
        assert_eq!(
            error.details.unwrap()["candidates"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn s023_r3_success_result_shape() {
        let query = q(
            json!({"space":"s","assert":{"kind":"value","locator":{"ref":"r31"},"value":"Madrid"}}),
        );
        let mut field = element("r31");
        field.value = Some("Madrid".into());
        let outcome = compare(&query, &with(vec![field]));
        let result = expect_success(&query, &outcome, 3, 212, 4);
        assert_eq!(
            result,
            json!({"passed":true,"kind":"value","not":false,
                   "expected":{"locator":{"ref":"r31"},"value":"Madrid","match":"exact"},
                   "actual":{"value":"Madrid","ref":"r31"},
                   "attempts":3,"elapsedMs":212,"navigationId":4})
        );
    }

    #[test]
    fn s023_lease_timeout_and_poll_defaults() {
        let read = q(json!({"space":"s","assert":{"kind":"title","title":"x"}}));
        assert!(!read.requires_lease());
        assert_eq!(read.timeout_ms(), DEFAULT_TIMEOUT_MS);
        assert_eq!(read.effective_poll_ms(), DEFAULT_POLL_MS);
        assert!(read.probe_options().is_none());
        let visual = q(
            json!({"space":"s","assert":{"kind":"screenshot","baseline":"home","updateBaseline":true},"pollMs":50,"timeoutMs":0}),
        );
        assert!(visual.requires_lease());
        assert_eq!(visual.timeout_ms(), 0);
        assert_eq!(visual.effective_poll_ms(), EXPECT_VISUAL_MIN_POLL_MS);
        assert_eq!(visual.kind_name(), "screenshot");
        let element_probe = q(json!({"space":"s","assert":{"kind":"attribute","locator":{"selector":"a"},"name":"href"}}))
            .probe_options()
            .unwrap();
        assert_eq!(element_probe["attribute"], "href");
        assert_eq!(element_probe["locator"]["strategy"], "selector");
        assert_eq!(element_probe["limit"], EXPECT_PROBE_MATCH_LIMIT);
    }

    #[test]
    fn s023_r16_visual_assertion_validation() {
        let visual = |assertion: Value| {
            let mut value = json!({"space":"s","assert":{"kind":"screenshot","baseline":"home"}});
            for (key, item) in assertion.as_object().unwrap() {
                value["assert"][key] = item.clone();
            }
            query(value)
        };
        assert!(visual(json!({})).is_ok());
        assert!(visual(json!({"mode":"element","ref":"r3","mask":[{"ref":"r4"},{"x":0,"y":0,"width":10,"height":10}]})).is_ok());
        assert!(visual(json!({"ref":"r3"})).is_ok(), "ref implies element");
        assert!(visual(json!({"clip":{"x":0,"y":0,"width":10,"height":10}})).is_ok());
        assert!(visual(json!({"maxDiffRatio":0.01,"threshold":0.2})).is_ok());
        for bad in [
            json!({"mode":"fullPage"}),
            json!({"mode":"element"}),
            json!({"mode":"viewport","ref":"r1"}),
            json!({"mode":"clip"}),
            json!({"threshold":1.5}),
            json!({"maxDiffRatio":2.0}),
            json!({"maxDiffPixels":1,"maxDiffRatio":0.1}),
            json!({"mask":[{"ref":"r1","x":0}]}),
            json!({"mask":[{"x":0,"y":0}]}),
            json!({"mask":[{}]}),
            json!({"baseline":"../etc"}),
        ] {
            assert!(visual(bad.clone()).is_err(), "{bad}");
        }
        assert!(
            query(json!({"space":"s","assert":{"kind":"screenshot","baseline":"home"},"not":true}))
                .is_err(),
            "not is not supported for screenshots"
        );
        assert!(
            query(json!({"space":"s","assert":{"kind":"text","text":"x"},"lease":"t"})).is_err(),
            "lease only with updateBaseline"
        );
    }

    #[test]
    fn s023_r16_visual_outcome_and_messages() {
        let query = q(
            json!({"space":"s","assert":{"kind":"screenshot","baseline":"home","maxDiffRatio":0.05}}),
        );
        let diff = VisualDiff {
            width: 10,
            height: 10,
            diff_pixels: 3,
            masked_pixels: 4,
            antialiased_pixels: 0,
        };
        let pass = visual_outcome(
            &query,
            &VisualCheck::Compared(VisualCompare::Compared(diff)),
        );
        assert!(pass.passed);
        assert_eq!(
            pass.actual,
            json!({"diffPixels":3,"diffRatio":0.03,"width":10,"height":10,"maskedPixels":4,"antialiasedPixels":0})
        );
        let strict = q(json!({"space":"s","assert":{"kind":"screenshot","baseline":"home"}}));
        let fail = visual_outcome(
            &strict,
            &VisualCheck::Compared(VisualCompare::Compared(diff)),
        );
        assert!(!fail.passed);
        assert_eq!(fail.reason, Some(ExpectReason::Mismatch));
        assert_eq!(
            expect_failure_message(&strict, &fail),
            "expected screenshot to match baseline \"home\"; 3 pixels differ (3.000 %)"
        );
        assert_eq!(
            strict.expected_json(false),
            json!({"baseline":"home","mode":"viewport","threshold":0.1,"maxDiffPixels":0,"masks":0,"ignoreAntialiasing":true})
        );
        let size = visual_outcome(
            &strict,
            &VisualCheck::Compared(VisualCompare::SizeMismatch {
                actual: (10, 5),
                baseline: (10, 6),
            }),
        );
        assert_eq!(size.reason, Some(ExpectReason::SizeMismatch));
        assert_eq!(
            size.actual,
            json!({"width":10,"height":5,"baselineWidth":10,"baselineHeight":6})
        );
        assert_eq!(
            expect_failure_message(&strict, &size),
            "expected screenshot to match baseline \"home\"; actual 10x5, baseline 10x6"
        );
        let env = visual_outcome(
            &strict,
            &VisualCheck::Environment {
                baseline_dpr: 1.0,
                current_dpr: 2.0,
            },
        );
        assert_eq!(env.reason, Some(ExpectReason::EnvironmentMismatch));
        assert_eq!(env.actual, json!({"dpr":2.0,"baselineDpr":1.0}));
        assert_eq!(
            expect_failure_message(&strict, &env),
            "expected screenshot to match baseline \"home\"; baseline DPR 1, current DPR 2"
        );
        let element = q(
            json!({"space":"s","assert":{"kind":"screenshot","baseline":"btn","ref":"r3","mask":[{"ref":"r4"}],"threshold":0.2}}),
        );
        assert_eq!(
            element.expected_json(false),
            json!({"baseline":"btn","mode":"element","ref":"r3","threshold":0.2,"maxDiffPixels":0,"masks":1,"ignoreAntialiasing":true})
        );
    }

    #[test]
    fn s023_plan_step_expect_parses_interpolates_and_has_no_effects() {
        let step: PlanStep = serde_json::from_value(json!({
            "op":"expect","as":"ok",
            "assert":{"kind":"value","locator":{"role":"textbox","name":"${field}"},"value":"${city}"},
            "timeoutMs":2000
        }))
        .unwrap();
        step.validate().unwrap();
        assert_eq!(step.op_name(), "expect");
        assert_eq!(step.as_var(), Some("ok"));
        assert!(!plan_step_has_effects(&step));
        let variables = BTreeMap::from([
            ("field".to_string(), "Ciudad".to_string()),
            ("city".to_string(), "Madrid".to_string()),
        ]);
        let command = step
            .interpolate(&variables)
            .unwrap()
            .to_command("sp", Some("lease-1"), 1_500)
            .unwrap();
        command.validate().unwrap();
        assert!(!command.requires_lease());
        let Command::Expect(query) = command else {
            panic!("expect command")
        };
        assert_eq!(query.space, "sp");
        assert_eq!(query.lease, None, "read-only steps never carry the lease");
        assert_eq!(query.as_var, None);
        assert_eq!(
            query.timeout_ms,
            Some(1_500),
            "capped by the plan's remaining time"
        );
        assert_eq!(
            query.assertion,
            serde_json::from_value(json!({"kind":"value","locator":{"role":"textbox","name":"Ciudad"},"value":"Madrid"})).unwrap()
        );
        // url/title/text/selector/ref and mask refs interpolate too.
        let step: PlanStep = serde_json::from_value(json!({
            "op":"expect","assert":{"kind":"screenshot","baseline":"home","ref":"${btn}","mask":[{"ref":"${clock}"}],"updateBaseline":true}
        }))
        .unwrap();
        step.validate().unwrap();
        let vars = BTreeMap::from([
            ("btn".to_string(), "r3".to_string()),
            ("clock".to_string(), "r9".to_string()),
        ]);
        let command = step
            .interpolate(&vars)
            .unwrap()
            .to_command("sp", Some("l"), 9_000)
            .unwrap();
        assert!(
            command.requires_lease(),
            "updateBaseline keeps the plan's lease"
        );
        assert_eq!(command.lease_token(), Some("l"));
        let Command::Expect(query) = command else {
            panic!()
        };
        let Assertion::Screenshot {
            reference, mask, ..
        } = &query.assertion
        else {
            panic!()
        };
        assert_eq!(reference.as_deref(), Some("r3"));
        assert_eq!(mask[0].reference.as_deref(), Some("r9"));
        for (kind, value) in [
            (
                "text",
                json!({"kind":"text","text":"${t}","locator":{"selector":"${s}"}}),
            ),
            ("url", json!({"kind":"url","url":"${t}"})),
            ("title", json!({"kind":"title","title":"${t}"})),
            (
                "attribute",
                json!({"kind":"attribute","locator":{"ref":"${s}"},"name":"${t}","value":"${t}"}),
            ),
        ] {
            let step: PlanStep =
                serde_json::from_value(json!({"op":"expect","assert":value})).unwrap();
            step.validate()
                .unwrap_or_else(|error| panic!("{kind}: {error:?}"));
            let vars = BTreeMap::from([
                ("t".to_string(), "Hola".to_string()),
                (
                    "s".to_string(),
                    if kind == "attribute" {
                        "r2".to_string()
                    } else {
                        "#a".to_string()
                    },
                ),
            ]);
            let interpolated = step.interpolate(&vars).unwrap();
            assert!(
                !serde_json::to_string(&interpolated).unwrap().contains("${"),
                "{kind}"
            );
        }
        for bad in [
            json!({"op":"expect","space":"x","assert":{"kind":"title","title":"t"}}),
            json!({"op":"expect","lease":"x","assert":{"kind":"title","title":"t"}}),
            json!({"op":"expect","assert":{"kind":"count","locator":{"selector":"li"}}}),
        ] {
            let step: PlanStep = serde_json::from_value(bad.clone()).unwrap();
            assert!(step.validate().is_err(), "{bad}");
        }
        let navigate: PlanStep =
            serde_json::from_value(json!({"op":"navigate","url":"http://x"})).unwrap();
        assert!(plan_step_has_effects(&navigate));
        let wait: PlanStep =
            serde_json::from_value(json!({"op":"wait","condition":{"kind":"load"}})).unwrap();
        assert!(!plan_step_has_effects(&wait));
    }

    #[test]
    fn s023_r11_plan_step_error_keeps_details() {
        let query = q(json!({"space":"s","assert":{"kind":"title","title":"Fin"}}));
        let outcome = compare(
            &query,
            &ExpectObservation {
                title: "Inicio".into(),
                ..Default::default()
            },
        );
        let error = expect_failure(&query, &outcome, 2, 30, 1, None);
        let entry = plan_step_error(&error);
        assert_eq!(entry["code"], "EXPECT_FAILED");
        assert_eq!(entry["message"], error.message);
        assert_eq!(entry["details"]["actual"], json!({"title":"Inicio"}));
        assert_eq!(entry["details"]["reason"], "mismatch");
        let plain = plan_step_error(&CommandError::invalid_argument("bad"));
        assert_eq!(plain, json!({"code":"INVALID_ARGUMENT","message":"bad"}));
    }

    #[test]
    fn s023_r13_evidence_records_assertion_and_reexecution_keeps_expect() {
        let mut recorder = EvidenceRecorder::new(
            "id".into(),
            "s".into(),
            EvidenceConfig::new(false, None, None, None),
            1_000,
            0,
        );
        // A passing, portable assertion.
        let title =
            q(json!({"space":"s","assert":{"kind":"title","title":"Fin"},"timeoutMs":1000}));
        let outcome = compare(
            &title,
            &ExpectObservation {
                title: "Fin".into(),
                ..Default::default()
            },
        );
        let passed = expect_success(&title, &outcome, 1, 3, 1);
        let params = serde_json::to_value(&title).unwrap();
        let seq = recorder
            .record_command("expect", &params, Ok(()), 3, Some(1), 1, 1_001)
            .unwrap();
        let assertion = expect_evidence_assertion(Ok(&passed)).unwrap();
        assert_eq!(assertion["passed"], true);
        assert_eq!(assertion["kind"], "title");
        assert!(assertion.get("attempts").is_none());
        recorder.record_assertion(seq, assertion);
        // A failing sensitive assertion: no secret in args, data or the plan.
        let secret = q(
            json!({"space":"s","assert":{"kind":"value","locator":{"ref":"r5"},"value":"hunter22"}}),
        );
        let mut field = ElementObservation {
            reference: "r5".into(),
            sensitive: true,
            visible: true,
            ..Default::default()
        };
        field.value = Some("hunter2".into());
        let outcome = compare(
            &secret,
            &ExpectObservation {
                total: 1,
                matches: vec![field],
                ..Default::default()
            },
        );
        let error = expect_failure(&secret, &outcome, 1, 3, 1, None);
        let params = serde_json::to_value(&secret).unwrap();
        let seq = recorder
            .record_command(
                "expect",
                &params,
                Err("EXPECT_FAILED"),
                3,
                Some(1),
                2,
                1_002,
            )
            .unwrap();
        let assertion = expect_evidence_assertion(Err(&error)).unwrap();
        assert_eq!(assertion["reason"], "mismatch");
        assert_eq!(assertion["passed"], false);
        recorder.record_assertion(seq, assertion);
        // Visual: updateBaseline is not replayed, a ref locator is not portable.
        let visual = q(
            json!({"space":"s","assert":{"kind":"screenshot","baseline":"home","ref":"r3","updateBaseline":true}}),
        );
        let params = serde_json::to_value(&visual).unwrap();
        recorder
            .record_command("expect", &params, Ok(()), 3, Some(1), 3, 1_003)
            .unwrap();
        // Spec 044-A: a visual assertion keeps its reference path for the report.
        let visual_failed = CommandError::new("EXPECT_FAILED", "x").with_details(json!({
            "kind": "screenshot", "not": false, "reason": "mismatch",
            "expected": {"baseline": "home"}, "baselinePath": "/b/home.png",
            "actual": {"actualPath": "/d/a.png", "diffPath": "/d/d.png"}
        }));
        let kept = expect_evidence_assertion(Err(&visual_failed)).unwrap();
        assert_eq!(kept["expected"]["baselinePath"], "/b/home.png");
        assert_eq!(kept["actual"]["diffPath"], "/d/d.png");
        // Non-assertion errors keep only their code.
        assert!(expect_evidence_assertion(Err(&CommandError::invalid_argument("x"))).is_none());
        let doc = recorder.timeline_document();
        let wire = doc.to_string();
        assert!(!wire.contains("hunter2"), "{wire}");
        let entries = doc["entries"].as_array().unwrap();
        assert_eq!(entries[0]["data"]["assertion"]["expected"]["title"], "Fin");
        assert_eq!(entries[0]["effects"], false);
        assert_eq!(entries[1]["args"]["assert"]["value"], "[redacted]");
        assert_eq!(
            entries[1]["data"]["assertion"]["expected"]["value"],
            "[redacted]"
        );
        let plan = &doc["reexecution"]["plan"]["steps"];
        assert_eq!(plan.as_array().unwrap().len(), 2, "{plan}");
        assert_eq!(
            plan[0],
            json!({"op":"expect","assert":{"kind":"title","title":"Fin"},"not":false,"timeoutMs":1000})
        );
        assert!(plan[1]["assert"].get("updateBaseline").is_none(), "{plan}");
        let annotations = &doc["reexecution"]["annotations"];
        assert_eq!(annotations[0]["portable"], true);
        assert_eq!(annotations[1]["portable"], false);
        assert_eq!(annotations[0]["effects"], false);
        let skipped = doc["reexecution"]["skipped"].as_array().unwrap();
        assert!(
            skipped
                .iter()
                .any(|s| s["op"] == "expect" && s["reason"] == "failed in source")
        );
        // The plan it derives parses back.
        let plan: Vec<PlanStep> = serde_json::from_value(plan.clone()).unwrap();
        plan.iter().for_each(|step| step.validate().unwrap());
    }

    #[test]
    fn s029_r1_cross_origin_frames_is_opt_in_for_locators_and_page_text() {
        // Off by default; accepted with role/name, text and selector locators and with the
        // page text assertion.
        let plain = q(
            json!({"space":"s","assert":{"kind":"state","locator":{"role":"button","name":"Pagar"},"state":"enabled"}}),
        );
        assert!(!plain.cross_origin_frames);
        for assertion in [
            json!({"kind":"state","locator":{"role":"button","name":"Pagar"},"state":"enabled"}),
            json!({"kind":"count","locator":{"selector":"li"},"min":1}),
            json!({"kind":"value","locator":{"text":"Ciudad"},"value":"x"}),
            json!({"kind":"attribute","locator":{"selector":"#a"},"name":"href"}),
            json!({"kind":"text","text":"Hola"}),
        ] {
            let query = q(json!({"space":"s","assert":assertion,"crossOriginFrames":true}));
            assert!(query.cross_origin_frames, "{assertion}");
        }
        // Meaningless with the host state, a ref (it already names its frame) or a capture.
        for assertion in [
            json!({"kind":"url","url":"x"}),
            json!({"kind":"title","title":"x"}),
            json!({"kind":"state","locator":{"ref":"f1:r2"},"state":"visible"}),
            json!({"kind":"screenshot","baseline":"home"}),
        ] {
            let error = query(json!({"space":"s","assert":assertion,"crossOriginFrames":true}))
                .unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{assertion}");
            assert!(
                error.message.contains("crossOriginFrames"),
                "{}",
                error.message
            );
        }
        // `false` is always accepted (the default spelled out).
        assert!(
            query(json!({"space":"s","assert":{"kind":"url","url":"x"},"crossOriginFrames":false}))
                .is_ok()
        );
        // Plan steps carry it through.
        let step: PlanStep = serde_json::from_value(json!({"op":"expect","assert":{"kind":"count","locator":{"selector":"li"},"min":1},"crossOriginFrames":true})).unwrap();
        step.validate().unwrap();
        let PlanStep::Expect(step) = step else {
            panic!("expect step")
        };
        assert!(step.cross_origin_frames);
    }

    #[test]
    fn s029_r1_candidates_and_actual_name_the_frame() {
        let query = q(
            json!({"space":"s","assert":{"kind":"state","locator":{"role":"button","name":"Pagar"},"state":"enabled"},"crossOriginFrames":true}),
        );
        let mut framed = element("f1:r3");
        framed.frame_id = Some("f1".into());
        // Ambiguous across the main document and an OOPIF: candidates carry frameId.
        let outcome = compare(&query, &with(vec![element("r2"), framed.clone()]));
        assert_eq!(outcome.reason, Some(ExpectReason::Ambiguous));
        assert_eq!(
            outcome.candidates,
            vec![
                json!({"ref":"r2","role":"textbox","name":"Ciudad"}),
                json!({"ref":"f1:r3","role":"textbox","name":"Ciudad","frameId":"f1"}),
            ]
        );
        // A unique match inside the frame passes and says where it is.
        let outcome = compare(&query, &with(vec![framed.clone()]));
        assert!(outcome.passed);
        assert_eq!(outcome.actual["ref"], "f1:r3");
        assert_eq!(outcome.actual["frameId"], "f1");
        // noMatch suggestions keep the frame too.
        let observation = ExpectObservation {
            near: vec![framed],
            ..Default::default()
        };
        let outcome = compare(&query, &observation);
        assert_eq!(outcome.reason, Some(ExpectReason::NoMatch));
        assert_eq!(outcome.candidates[0]["frameId"], "f1");
        // The probe's JSON shape parses (`frameId` is optional).
        let parsed: ElementObservation =
            serde_json::from_value(json!({"ref":"r1","frameId":"f2"})).unwrap();
        assert_eq!(parsed.frame_id.as_deref(), Some("f2"));
        let parsed: ElementObservation = serde_json::from_value(json!({"ref":"r1"})).unwrap();
        assert_eq!(parsed.frame_id, None);
    }

    #[test]
    fn s029_r4_ignore_antialiasing_is_an_opt_out_flag() {
        let visual = |extra: Value| {
            let mut value = json!({"space":"s","assert":{"kind":"screenshot","baseline":"home"}});
            for (key, item) in extra.as_object().unwrap() {
                value["assert"][key] = item.clone();
            }
            query(value)
        };
        let default = visual(json!({})).unwrap();
        assert_eq!(
            default.ignore_antialiasing(),
            EXPECT_DEFAULT_IGNORE_ANTIALIASING
        );
        assert!(
            default.ignore_antialiasing(),
            "antialias detection is on by default"
        );
        let off = visual(json!({"ignoreAntialiasing":false})).unwrap();
        assert!(!off.ignore_antialiasing());
        assert_eq!(off.expected_json(false)["ignoreAntialiasing"], false);
        assert_eq!(default.expected_json(false)["ignoreAntialiasing"], true);
        // Only for visual assertions.
        assert!(
            query(
                json!({"space":"s","assert":{"kind":"text","text":"x","ignoreAntialiasing":true}})
            )
            .is_err()
        );
        let capability = expect_capability();
        assert_eq!(capability["visual"]["antialiasDetection"], true);
        assert_eq!(capability["visual"]["ignoreAntialiasingDefault"], true);
        assert_eq!(capability["crossOriginFrames"], "opt-in");
        assert_eq!(capability["visual"]["baselines"], "<baselines>/<name>.png");
    }

    #[test]
    fn s029_r4_visual_outcome_reports_antialiased_pixels() {
        let query = q(json!({"space":"s","assert":{"kind":"screenshot","baseline":"home"}}));
        let diff = VisualDiff {
            width: 10,
            height: 10,
            diff_pixels: 0,
            masked_pixels: 0,
            antialiased_pixels: 7,
        };
        let outcome = visual_outcome(
            &query,
            &VisualCheck::Compared(VisualCompare::Compared(diff)),
        );
        assert!(outcome.passed);
        assert_eq!(outcome.actual["antialiasedPixels"], 7);
    }
}
