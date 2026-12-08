//! Spec 015: Canopy design tools — wire parameters, validation and the per-space overlay
//! state kept on the host side.
//!
//! The tools are a native port of Canopy Ruler (MIT, Gustavo Gutiérrez). Pure logic only:
//! the CEF adapter injects the in-page runtime and renders the [`CanopyState::scene`]; the
//! page never owns the state, so overlays survive navigation (when opted in) and disabling
//! one layer never wipes another.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// Shapes (drawings and highlights) kept per space.
pub const MAX_CANOPY_SHAPES: usize = 200;
/// Measurement rulers kept per space.
pub const MAX_CANOPY_RULERS: usize = 50;
pub const DEFAULT_CANOPY_FIND_LIMIT: u32 = 50;
pub const MAX_CANOPY_FIND_LIMIT: u32 = 200;
pub const DEFAULT_CANOPY_XRAY_ELEMENTS: u32 = 1_500;
pub const MAX_CANOPY_XRAY_ELEMENTS: u32 = 5_000;
pub const DEFAULT_CANOPY_PALETTE: u32 = 16;
pub const MAX_CANOPY_PALETTE: u32 = 64;
pub const MAX_CANOPY_MARKER_POINTS: usize = 512;
pub const MAX_CANOPY_TEXT_CHARS: usize = 500;
pub const MAX_CANOPY_LABEL_CHARS: usize = 200;
pub const MAX_CANOPY_SELECTOR_BYTES: usize = 1_000;
pub const MAX_CANOPY_STEP: u32 = 999;
/// Coordinates are CSS pixels; anything beyond this is a caller bug, not a page.
pub const CANOPY_COORD_LIMIT: f64 = 1_000_000.0;
pub const DEFAULT_CANOPY_LASER_MS: u64 = 1_500;
pub const MAX_CANOPY_LASER_MS: u64 = 10_000;
/// Version of the in-page runtime contract; a page holding another version is rebuilt.
pub const CANOPY_RUNTIME_VERSION: u32 = 1;

pub const CANOPY_ACTIONS: [&str; 23] = [
    "status",
    "enable",
    "disable",
    "reset",
    "inspect",
    "measure",
    "ruler",
    "pageRulers",
    "color",
    "font",
    "xray",
    "find",
    "grid",
    "cssGrid",
    "breakpoints",
    "viewport",
    "page",
    "draw",
    "highlight",
    "laser",
    "style",
    "align",
    "compare",
];

/// Overlay layers. Content layers (`rulers`, `drawings`, `marks`) are visible by default
/// and start empty; tool layers (`grid`, `pageRulers`, `xray`, `breakpoints`) start off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CanopyTool {
    Grid,
    PageRulers,
    Xray,
    Breakpoints,
    Rulers,
    Drawings,
    Marks,
}
pub const CANOPY_TOOLS: [CanopyTool; 7] = [
    CanopyTool::Grid,
    CanopyTool::PageRulers,
    CanopyTool::Xray,
    CanopyTool::Breakpoints,
    CanopyTool::Rulers,
    CanopyTool::Drawings,
    CanopyTool::Marks,
];
impl CanopyTool {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::PageRulers => "pageRulers",
            Self::Xray => "xray",
            Self::Breakpoints => "breakpoints",
            Self::Rulers => "rulers",
            Self::Drawings => "drawings",
            Self::Marks => "marks",
        }
    }
    pub fn parse(name: &str) -> Result<Self, CommandError> {
        CANOPY_TOOLS
            .into_iter()
            .find(|tool| tool.as_str() == name)
            .ok_or_else(|| {
                CommandError::invalid_argument(format!(
                    "unknown canopy tool {name:?}; expected one of grid, pageRulers, xray, \
                     breakpoints, rulers, drawings, marks"
                ))
            })
    }
    fn is_content(self) -> bool {
        matches!(self, Self::Rulers | Self::Drawings | Self::Marks)
    }
}

/// A point or element on the wire: `ref` (+ optional `revision`), `selector`, or `x`/`y`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CanopyPoint {
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    /// Spec 041 R4 (`align` only): elements by role (+ name) or text, like Canopy `find`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Flat wire parameters of `canopy` (and of the `canopy` plan step). `action` selects the
/// tool; `verb` the sub-operation of `ruler` and `draw` (`op` is the plan-step tag), and
/// `on` switches `grid`, `xray` and `pageRulers`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CanopyQuery {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub space: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<CanopyPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<CanopyPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f64; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub highlight: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draw: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub persist: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frames: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_overlays: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gutter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_elements: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Spec 041 R1 (`style`): computed properties to read (allowlist).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pseudo: Option<String>,
    /// Spec 041 R1 (`style`): pseudo-class forced only during the read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Spec 041 R4 (`align`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// Spec 043 R06 (`align`): fail with `EXPECT_FAILED` when a pair is out of tolerance.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub assert: bool,
    /// Spec 043 R06 (043-C, `style`): expected computed values; every match must have
    /// them, else `EXPECT_FAILED` (`reason:"styleMismatch"`); no match is `NO_MATCH`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<std::collections::BTreeMap<String, String>>,
    /// Spec 043 R03 (`compare`): the other spaces (1–3) the read runs in, after `space`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spaces: Option<Vec<String>>,
    /// Spec 043 R03 (`compare`): the read to run in each space: `style` or `align`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}

/// Spec 041: a set of elements (`style`, `align`): one `ref`, or every match of a
/// selector / text / role (+ name), matched like Canopy `find`.
#[derive(Debug, Clone, PartialEq)]
pub enum CanopyElements {
    Ref {
        reference: String,
        revision: Option<u64>,
    },
    Query(FindQuery),
}
impl CanopyElements {
    pub fn reference(&self) -> Option<(&str, Option<u64>)> {
        match self {
            Self::Ref {
                reference,
                revision,
            } => Some((reference, *revision)),
            Self::Query(_) => None,
        }
    }
}

/// What an element-or-point action targets.
#[derive(Debug, Clone, PartialEq)]
pub enum CanopyTarget {
    Ref {
        reference: String,
        revision: Option<u64>,
    },
    Selector(String),
    Point {
        x: f64,
        y: f64,
    },
}
impl CanopyTarget {
    pub fn to_json(&self) -> Value {
        match self {
            Self::Ref {
                reference,
                revision,
            } => json!({"ref": reference, "revision": revision}),
            Self::Selector(selector) => json!({"selector": selector}),
            Self::Point { x, y } => json!({"x": x, "y": y}),
        }
    }
    pub fn reference(&self) -> Option<&str> {
        match self {
            Self::Ref { reference, .. } => Some(reference),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CanopyAnchor {
    #[default]
    Document,
    Viewport,
}
impl CanopyAnchor {
    fn parse(value: Option<&str>) -> Result<Self, CommandError> {
        match value {
            None | Some("document") => Ok(Self::Document),
            Some("viewport") => Ok(Self::Viewport),
            Some(other) => Err(CommandError::invalid_argument(format!(
                "anchor must be document or viewport, not {other:?}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    Rect,
    Ellipse,
    Line,
    Arrow,
    Text,
    Marker,
    Highlight,
}
impl ShapeKind {
    fn parse(value: &str) -> Result<Self, CommandError> {
        Ok(match value {
            "rect" => Self::Rect,
            "ellipse" => Self::Ellipse,
            "line" => Self::Line,
            "arrow" => Self::Arrow,
            "text" => Self::Text,
            "marker" => Self::Marker,
            "highlight" => Self::Highlight,
            other => {
                return Err(CommandError::invalid_argument(format!(
                    "unknown shape {other:?}; expected rect, ellipse, line, arrow, text, \
                     marker or highlight"
                )));
            }
        })
    }
    fn default_stroke(self) -> f64 {
        match self {
            Self::Marker => 4.0,
            Self::Text => 1.0,
            _ => 2.0,
        }
    }
}

/// Geometry of a shape in CSS pixels of its anchor (document or viewport).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ShapeGeometry {
    Box {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    Segment {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Points {
        points: Vec<[f64; 2]>,
    },
    Point {
        x: f64,
        y: f64,
    },
    /// Follows an element (`ref` or `selector`), re-measured while the layer is shown.
    Element,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanopyShape {
    pub id: String,
    pub kind: ShapeKind,
    pub anchor: CanopyAnchor,
    pub geometry: ShapeGeometry,
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    pub color: String,
    pub stroke_width: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    pub opacity: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub persist: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanopyRuler {
    pub id: String,
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub anchor: CanopyAnchor,
    pub color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub persist: bool,
}
impl CanopyRuler {
    /// Ruler with its measured length, deltas and angle (degrees, screen Y down).
    pub fn to_json(&self) -> Value {
        let dx = self.to[0] - self.from[0];
        let dy = self.to[1] - self.from[1];
        let mut value = serde_json::to_value(self).unwrap_or(Value::Null);
        value["dx"] = json!(round2(dx));
        value["dy"] = json!(round2(dy));
        value["length"] = json!(round2(dx.hypot(dy)));
        value["angle"] = json!(round2(dy.atan2(dx).to_degrees()));
        value
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanopyGrid {
    pub size: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    pub gutter: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f64>,
    pub margin: f64,
}
impl Default for CanopyGrid {
    fn default() -> Self {
        Self {
            size: 8.0,
            color: None,
            columns: None,
            gutter: 16.0,
            max_width: None,
            margin: 0.0,
        }
    }
}

/// Shape spec before it gets an id (validated `draw add` / `highlight`).
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeSpec {
    pub kind: ShapeKind,
    pub anchor: CanopyAnchor,
    pub geometry: ShapeGeometry,
    pub reference: Option<String>,
    pub selector: Option<String>,
    pub color: Option<String>,
    pub stroke_width: f64,
    pub fill: Option<String>,
    pub opacity: f64,
    pub label: Option<String>,
    pub step: Option<u32>,
    pub text: Option<String>,
    pub persist: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FindQuery {
    Selector(String),
    Text(String),
    Role { role: String, name: Option<String> },
}

impl FindQuery {
    /// Spec 030 R5: Canopy `find` matches through the core `find` probe (same roles, same
    /// name normalization). Canopy keeps its case-insensitive substring rule
    /// (`exact:false`), its numbering and its highlight; an empty name means any name.
    pub fn core_locator(&self) -> Locator {
        match self {
            FindQuery::Selector(selector) => Locator {
                selector: Some(selector.clone()),
                ..Default::default()
            },
            FindQuery::Text(text) => Locator {
                text: Some(text.clone()),
                exact: Some(false),
                ..Default::default()
            },
            FindQuery::Role { role, name } => {
                let name = name.clone().filter(|name| !name.trim().is_empty());
                Locator {
                    role: Some(role.clone()),
                    // `exact` only applies with a name.
                    exact: name.is_some().then_some(false),
                    name,
                    ..Default::default()
                }
            }
        }
    }
}

/// A validated `canopy` request.
#[derive(Debug, Clone, PartialEq)]
pub enum CanopyRequest {
    Status,
    Enable(Vec<CanopyTool>),
    Disable(Vec<CanopyTool>),
    /// `None` resets every layer.
    Reset(Option<Vec<CanopyTool>>),
    Inspect {
        target: CanopyTarget,
        highlight: bool,
    },
    Measure {
        from: CanopyTarget,
        to: CanopyTarget,
        draw: bool,
    },
    RulerAdd {
        from: [f64; 2],
        to: [f64; 2],
        anchor: CanopyAnchor,
        color: Option<String>,
        label: Option<String>,
        persist: bool,
    },
    RulerList,
    RulerRemove(String),
    RulerClear,
    PageRulers(bool),
    Color {
        target: CanopyTarget,
        include_overlays: bool,
    },
    Font {
        target: CanopyTarget,
    },
    Xray {
        on: bool,
        max_elements: u32,
    },
    Find {
        query: FindQuery,
        limit: u32,
        highlight: bool,
        frames: bool,
    },
    Grid {
        on: bool,
        config: Option<CanopyGrid>,
    },
    CssGrid {
        target: CanopyTarget,
    },
    Breakpoints {
        draw: bool,
    },
    Viewport,
    Page {
        palette: bool,
        limit: u32,
    },
    DrawAdd(ShapeSpec),
    DrawList,
    DrawRemove(String),
    DrawUndo,
    DrawClear,
    Laser {
        x: f64,
        y: f64,
        duration_ms: u64,
    },
    /// Spec 041 R1: computed CSS of each match (read-only).
    Style {
        elements: CanopyElements,
        properties: StyleProperties,
        pseudo: Option<String>,
        state: Option<String>,
        limit: u32,
    },
    /// Spec 041 R4: alignment deltas between two element sets (read-only).
    Align {
        from: CanopyElements,
        to: CanopyElements,
        axis: AlignAxis,
        mode: AlignMode,
        tolerance: Option<f64>,
        limit: u32,
        /// Spec 043 R06: out-of-tolerance pairs fail with `EXPECT_FAILED`.
        assert: bool,
    },
    /// Spec 043 R03: one `style`/`align` read in each space (`spaces` = base first).
    Compare {
        read: Box<CanopyRequest>,
        spaces: Vec<String>,
    },
}

impl CanopyRequest {
    /// Actions that change what the page shows. They are lease-gated like other mutating
    /// commands; pure reads are not.
    pub fn is_mutating(&self) -> bool {
        match self {
            Self::Status
            | Self::RulerList
            | Self::Color { .. }
            | Self::Font { .. }
            | Self::CssGrid { .. }
            | Self::Viewport
            | Self::Page { .. }
            | Self::Style { .. }
            | Self::Align { .. }
            | Self::Compare { .. }
            | Self::DrawList => false,
            Self::Inspect { highlight, .. } | Self::Find { highlight, .. } => *highlight,
            Self::Measure { draw, .. } | Self::Breakpoints { draw } => *draw,
            _ => true,
        }
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn coordinate(value: f64, name: &str) -> Result<f64, CommandError> {
    if !value.is_finite() || value.abs() > CANOPY_COORD_LIMIT {
        return Err(CommandError::invalid_argument(format!(
            "{name} must be a finite number within ±{CANOPY_COORD_LIMIT}"
        )));
    }
    Ok(value)
}

fn length(value: f64, name: &str) -> Result<f64, CommandError> {
    let value = coordinate(value, name)?;
    if value <= 0.0 {
        return Err(CommandError::invalid_argument(format!(
            "{name} must be > 0"
        )));
    }
    Ok(value)
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, normalized to lowercase.
pub fn parse_canopy_color(value: &str) -> Result<String, CommandError> {
    let hex = value.strip_prefix('#').unwrap_or("");
    if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(format!("#{}", hex.to_ascii_lowercase()))
    } else {
        Err(CommandError::invalid_argument(format!(
            "color must be #rgb, #rgba, #rrggbb or #rrggbbaa, not {value:?}"
        )))
    }
}

fn bounded_text(value: &str, max: usize, name: &str) -> Result<String, CommandError> {
    if value.chars().count() > max {
        return Err(CommandError::invalid_argument(format!(
            "{name} exceeds {max} characters"
        )));
    }
    if value.chars().any(|c| c.is_control() && c != '\n') {
        return Err(CommandError::invalid_argument(format!(
            "{name} cannot contain control characters"
        )));
    }
    Ok(value.to_string())
}

fn selector(value: &str) -> Result<String, CommandError> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CANOPY_SELECTOR_BYTES {
        return Err(CommandError::invalid_argument(format!(
            "selector must be 1..={MAX_CANOPY_SELECTOR_BYTES} bytes"
        )));
    }
    Ok(trimmed.to_string())
}

fn target_of(
    reference: &Option<String>,
    revision: Option<u64>,
    selector_value: &Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    name: &str,
) -> Result<Option<CanopyTarget>, CommandError> {
    let point = x.is_some() || y.is_some();
    let given = [reference.is_some(), selector_value.is_some(), point]
        .iter()
        .filter(|given| **given)
        .count();
    if given > 1 {
        return Err(CommandError::invalid_argument(format!(
            "{name}: use exactly one of ref, selector or x/y"
        )));
    }
    if revision.is_some() && reference.is_none() {
        return Err(CommandError::invalid_argument("revision requires a ref"));
    }
    if let Some(reference) = reference {
        validate_reference(reference)?;
        return Ok(Some(CanopyTarget::Ref {
            reference: reference.clone(),
            revision,
        }));
    }
    if let Some(value) = selector_value {
        return Ok(Some(CanopyTarget::Selector(selector(value)?)));
    }
    match (x, y) {
        (Some(x), Some(y)) => Ok(Some(CanopyTarget::Point {
            x: coordinate(x, "x")?,
            y: coordinate(y, "y")?,
        })),
        (None, None) => Ok(None),
        _ => Err(CommandError::invalid_argument(format!(
            "{name}: x and y go together"
        ))),
    }
}

/// Spec 041: an element set — exactly one of ref (+ revision), selector, text or role
/// (+ name), validated like Canopy `find`.
fn elements_of(
    reference: &Option<String>,
    revision: Option<u64>,
    selector_value: &Option<String>,
    text: &Option<String>,
    role: &Option<String>,
    name: &Option<String>,
    what: &str,
) -> Result<CanopyElements, CommandError> {
    let given = [
        reference.is_some(),
        selector_value.is_some(),
        text.is_some(),
        role.is_some(),
    ]
    .iter()
    .filter(|given| **given)
    .count();
    if given != 1 {
        return Err(CommandError::invalid_argument(format!(
            "{what} requires exactly one of ref, selector, text or role (+ name)"
        )));
    }
    if name.is_some() && role.is_none() {
        return Err(CommandError::invalid_argument(format!(
            "{what}: name only applies to role"
        )));
    }
    if revision.is_some() && reference.is_none() {
        return Err(CommandError::invalid_argument("revision requires a ref"));
    }
    if let Some(reference) = reference {
        validate_reference(reference)?;
        return Ok(CanopyElements::Ref {
            reference: reference.clone(),
            revision,
        });
    }
    if let Some(value) = selector_value {
        return Ok(CanopyElements::Query(FindQuery::Selector(selector(value)?)));
    }
    if let Some(text) = text {
        let text = text.trim();
        if text.is_empty() {
            return Err(CommandError::invalid_argument(format!(
                "{what}: text cannot be empty"
            )));
        }
        return Ok(CanopyElements::Query(FindQuery::Text(bounded_text(
            text,
            MAX_CANOPY_TEXT_CHARS,
            "text",
        )?)));
    }
    let role = role.as_deref().unwrap_or_default();
    Ok(CanopyElements::Query(FindQuery::Role {
        role: bounded_text(role.trim(), 64, "role")?,
        name: name
            .as_deref()
            .map(|n| bounded_text(n, MAX_CANOPY_LABEL_CHARS, "name"))
            .transpose()?,
    }))
}

fn require_target(target: Option<CanopyTarget>, name: &str) -> Result<CanopyTarget, CommandError> {
    target.ok_or_else(|| {
        CommandError::invalid_argument(format!("{name} requires ref, selector or x/y"))
    })
}

fn point_target(point: &Option<CanopyPoint>, name: &str) -> Result<CanopyTarget, CommandError> {
    let point = point
        .as_ref()
        .ok_or_else(|| CommandError::invalid_argument(format!("measure requires `{name}`")))?;
    if point.role.is_some() || point.name.is_some() || point.text.is_some() {
        return Err(CommandError::invalid_argument(format!(
            "measure `{name}` takes ref, selector or x/y (role/name/text are for align)"
        )));
    }
    require_target(
        target_of(
            &point.reference,
            point.revision,
            &point.selector,
            point.x,
            point.y,
            name,
        )?,
        name,
    )
}

fn xy(point: &Option<CanopyPoint>, name: &str) -> Result<[f64; 2], CommandError> {
    match point {
        Some(CanopyPoint {
            reference: None,
            revision: None,
            selector: None,
            x: Some(x),
            y: Some(y),
            role: None,
            name: None,
            text: None,
        }) => Ok([coordinate(*x, name)?, coordinate(*y, name)?]),
        _ => Err(CommandError::invalid_argument(format!(
            "`{name}` must be a point {{x, y}}"
        ))),
    }
}

fn tools(values: &Option<Vec<String>>, required: bool) -> Result<Vec<CanopyTool>, CommandError> {
    match values {
        None if required => Err(CommandError::invalid_argument(
            "tools is required (grid, pageRulers, xray, breakpoints, rulers, drawings, marks)",
        )),
        None => Ok(Vec::new()),
        Some(values) if values.is_empty() => {
            Err(CommandError::invalid_argument("tools cannot be empty"))
        }
        Some(values) => {
            let mut out: Vec<CanopyTool> = Vec::new();
            for value in values {
                let tool = CanopyTool::parse(value)?;
                if !out.contains(&tool) {
                    out.push(tool);
                }
            }
            Ok(out)
        }
    }
}

fn on_off(on: Option<bool>) -> bool {
    on.unwrap_or(true)
}

fn bounded_u32(
    value: Option<u32>,
    default: u32,
    max: u32,
    name: &str,
) -> Result<u32, CommandError> {
    let value = value.unwrap_or(default);
    if !(1..=max).contains(&value) {
        return Err(CommandError::invalid_argument(format!(
            "{name} must be 1..={max}"
        )));
    }
    Ok(value)
}

impl CanopyQuery {
    /// Fields each action accepts besides `space`, `lease`, `as`, `action`, `verb` and `on`.
    fn allowed_fields(action: &str) -> &'static [&'static str] {
        match action {
            "status" | "viewport" => &[],
            "enable" | "disable" | "reset" => &["tools"],
            "inspect" => &["ref", "revision", "selector", "x", "y", "highlight"],
            "measure" => &["from", "to", "draw"],
            "ruler" => &["from", "to", "anchor", "color", "label", "persist", "id"],
            "pageRulers" => &[],
            "color" => &["ref", "revision", "selector", "x", "y", "includeOverlays"],
            "font" | "cssGrid" => &["ref", "revision", "selector"],
            "xray" => &["maxElements"],
            "find" => &[
                "selector",
                "text",
                "role",
                "name",
                "limit",
                "highlight",
                "frames",
            ],
            "grid" => &["size", "color", "columns", "gutter", "maxWidth", "margin"],
            "breakpoints" => &["draw"],
            "page" => &["palette", "limit"],
            "draw" | "highlight" => &[
                "shape",
                "ref",
                "revision",
                "selector",
                "x",
                "y",
                "width",
                "height",
                "from",
                "to",
                "points",
                "anchor",
                "color",
                "fill",
                "strokeWidth",
                "opacity",
                "label",
                "step",
                "text",
                "persist",
                "id",
            ],
            "laser" => &["x", "y", "durationMs"],
            "style" => &[
                "ref",
                "revision",
                "selector",
                "text",
                "role",
                "name",
                "properties",
                "pseudo",
                "state",
                "limit",
                "expect",
            ],
            "align" => &["from", "to", "axis", "mode", "tolerance", "limit", "assert"],
            "compare" => &[
                "spaces",
                "read",
                "selector",
                "text",
                "role",
                "name",
                "properties",
                "pseudo",
                "state",
                "limit",
                "from",
                "to",
                "axis",
                "mode",
                "tolerance",
            ],
            _ => &[],
        }
    }

    /// Reject parameters the action ignores: a typo must fail, not silently do nothing.
    fn check_fields(&self) -> Result<(), CommandError> {
        let Value::Object(map) = serde_json::to_value(self).unwrap_or(Value::Null) else {
            return Ok(());
        };
        let allowed = Self::allowed_fields(&self.action);
        let unused: Vec<&String> = map
            .keys()
            .filter(|key| {
                !matches!(
                    key.as_str(),
                    "space" | "lease" | "as" | "action" | "verb" | "on"
                )
            })
            .filter(|key| !allowed.contains(&key.as_str()))
            .collect();
        if let Some(key) = unused.first() {
            return Err(CommandError::invalid_argument(format!(
                "canopy {} does not accept `{key}`",
                self.action
            )));
        }
        if self.verb.is_some() && !matches!(self.action.as_str(), "ruler" | "draw") {
            return Err(CommandError::invalid_argument(format!(
                "canopy {} does not take `verb`",
                self.action
            )));
        }
        if self.on.is_some() && !matches!(self.action.as_str(), "grid" | "xray" | "pageRulers") {
            return Err(CommandError::invalid_argument(format!(
                "canopy {} does not take `on`",
                self.action
            )));
        }
        Ok(())
    }

    pub fn parse(&self) -> Result<CanopyRequest, CommandError> {
        if !CANOPY_ACTIONS.contains(&self.action.as_str()) {
            return Err(CommandError::invalid_argument(format!(
                "unknown canopy action {:?}; expected one of {}",
                self.action,
                CANOPY_ACTIONS.join(", ")
            )));
        }
        self.check_fields()?;
        let target = || {
            target_of(
                &self.reference,
                self.revision,
                &self.selector,
                self.x,
                self.y,
                &self.action,
            )
        };
        let element = || -> Result<CanopyTarget, CommandError> {
            if self.x.is_some() || self.y.is_some() {
                return Err(CommandError::invalid_argument(format!(
                    "{} requires ref or selector",
                    self.action
                )));
            }
            require_target(target()?, &self.action)
        };
        Ok(match self.action.as_str() {
            "status" => CanopyRequest::Status,
            "viewport" => CanopyRequest::Viewport,
            "enable" => CanopyRequest::Enable(tools(&self.tools, true)?),
            "disable" => CanopyRequest::Disable(tools(&self.tools, true)?),
            "reset" => CanopyRequest::Reset(match &self.tools {
                None => None,
                Some(_) => Some(tools(&self.tools, true)?),
            }),
            "inspect" => CanopyRequest::Inspect {
                target: require_target(target()?, "inspect")?,
                highlight: self.highlight,
            },
            "measure" => CanopyRequest::Measure {
                from: point_target(&self.from, "from")?,
                to: point_target(&self.to, "to")?,
                draw: self.draw,
            },
            "ruler" => self.parse_ruler()?,
            "pageRulers" => CanopyRequest::PageRulers(on_off(self.on)),
            "color" => CanopyRequest::Color {
                target: require_target(target()?, "color")?,
                include_overlays: self.include_overlays,
            },
            "font" => CanopyRequest::Font { target: element()? },
            "cssGrid" => CanopyRequest::CssGrid { target: element()? },
            "xray" => CanopyRequest::Xray {
                on: on_off(self.on),
                max_elements: bounded_u32(
                    self.max_elements,
                    DEFAULT_CANOPY_XRAY_ELEMENTS,
                    MAX_CANOPY_XRAY_ELEMENTS,
                    "maxElements",
                )?,
            },
            "find" => self.parse_find()?,
            "grid" => self.parse_grid()?,
            "breakpoints" => CanopyRequest::Breakpoints { draw: self.draw },
            "page" => CanopyRequest::Page {
                palette: self.palette.unwrap_or(true),
                limit: bounded_u32(
                    self.limit,
                    DEFAULT_CANOPY_PALETTE,
                    MAX_CANOPY_PALETTE,
                    "limit",
                )?,
            },
            "draw" => self.parse_draw()?,
            "highlight" => {
                if self.shape.as_deref().is_some_and(|s| s != "highlight") {
                    return Err(CommandError::invalid_argument(
                        "highlight draws shape highlight; use draw for other shapes",
                    ));
                }
                if self.verb.is_some() || self.id.is_some() {
                    return Err(CommandError::invalid_argument(
                        "highlight only adds; use draw remove/undo/clear",
                    ));
                }
                CanopyRequest::DrawAdd(self.shape_spec(ShapeKind::Highlight)?)
            }
            "laser" => {
                let (Some(x), Some(y)) = (self.x, self.y) else {
                    return Err(CommandError::invalid_argument("laser requires x and y"));
                };
                let duration_ms = self.duration_ms.unwrap_or(DEFAULT_CANOPY_LASER_MS);
                if !(100..=MAX_CANOPY_LASER_MS).contains(&duration_ms) {
                    return Err(CommandError::invalid_argument(format!(
                        "durationMs must be 100..={MAX_CANOPY_LASER_MS}"
                    )));
                }
                CanopyRequest::Laser {
                    x: coordinate(x, "x")?,
                    y: coordinate(y, "y")?,
                    duration_ms,
                }
            }
            "style" => self.parse_style()?,
            "align" => self.parse_align()?,
            "compare" => self.parse_compare()?,
            _ => unreachable!("action checked above"),
        })
    }

    /// Spec 043 R03: the inner read with this query's fields, run once per space.
    pub fn compare_read_query(&self, space: &str) -> CanopyQuery {
        CanopyQuery {
            space: space.to_string(),
            action: self.read.clone().unwrap_or_default(),
            spaces: None,
            read: None,
            lease: None,
            as_var: None,
            ..self.clone()
        }
    }

    fn parse_compare(&self) -> Result<CanopyRequest, CommandError> {
        let others = self.spaces.as_deref().unwrap_or_default();
        if others.is_empty() || others.len() + 1 > MAX_COMPARE_SPACES {
            return Err(CommandError::invalid_argument(format!(
                "compare requires spaces: 1..={} other spaces besides `space` ({}–{} in total)",
                MAX_COMPARE_SPACES - 1,
                MIN_COMPARE_SPACES,
                MAX_COMPARE_SPACES
            )));
        }
        let mut spaces = vec![self.space.clone()];
        for space in others {
            if space.trim().is_empty() || spaces.contains(space) {
                return Err(CommandError::invalid_argument(format!(
                    "compare spaces must be distinct ids different from `space`; got {space:?}"
                )));
            }
            spaces.push(space.clone());
        }
        let read = match self.read.as_deref() {
            Some(read @ ("style" | "align")) => read,
            other => {
                return Err(CommandError::invalid_argument(format!(
                    "compare read must be style or align, not {other:?}"
                )));
            }
        };
        let request = self.compare_read_query(&self.space).parse()?;
        let has_ref = match &request {
            CanopyRequest::Style { elements, .. } => elements.reference().is_some(),
            CanopyRequest::Align { from, to, .. } => {
                from.reference().is_some() || to.reference().is_some()
            }
            _ => false,
        };
        if has_ref {
            return Err(CommandError::invalid_argument(format!(
                "compare {read} takes selector, text or role (+ name): refs belong to one space"
            )));
        }
        Ok(CanopyRequest::Compare {
            read: Box::new(request),
            spaces,
        })
    }

    fn parse_style(&self) -> Result<CanopyRequest, CommandError> {
        let elements = elements_of(
            &self.reference,
            self.revision,
            &self.selector,
            &self.text,
            &self.role,
            &self.name,
            "style",
        )?;
        let pseudo = match self.pseudo.as_deref() {
            None => None,
            Some(value) if CANOPY_STYLE_PSEUDOS.contains(&value) => Some(value.to_string()),
            Some(other) => {
                return Err(CommandError::invalid_argument(format!(
                    "style pseudo must be one of {}, not {other:?}",
                    CANOPY_STYLE_PSEUDOS.join(", ")
                )));
            }
        };
        let state = match self.state.as_deref() {
            None => None,
            Some(value) if CANOPY_STYLE_STATES.contains(&value) => Some(value.to_string()),
            Some(other) => {
                return Err(CommandError::invalid_argument(format!(
                    "style state must be one of {}, not {other:?}",
                    CANOPY_STYLE_STATES.join(", ")
                )));
            }
        };
        // Spec 043 R06: the expected values name the properties to read when `properties`
        // is absent; with `properties`, every expected name must be one of them.
        let expected: Option<Vec<String>> = self
            .expect
            .as_ref()
            .map(|expect| expect.keys().cloned().collect());
        if let Some(names) = &expected {
            if names.is_empty() {
                return Err(CommandError::invalid_argument(
                    "style expect must name at least one property",
                ));
            }
            if let Some(properties) = &self.properties
                && let Some(missing) = names.iter().find(|name| !properties.contains(name))
            {
                return Err(CommandError::invalid_argument(format!(
                    "style expect names {missing:?}, which is not in properties"
                )));
            }
        }
        let properties = self.properties.as_deref().or(expected.as_deref());
        Ok(CanopyRequest::Style {
            elements,
            properties: style_properties(properties)?,
            pseudo,
            state,
            limit: bounded_u32(
                self.limit,
                DEFAULT_CANOPY_STYLE_LIMIT,
                MAX_CANOPY_STYLE_LIMIT,
                "limit",
            )?,
        })
    }

    fn parse_align(&self) -> Result<CanopyRequest, CommandError> {
        let side =
            |point: &Option<CanopyPoint>, name: &str| -> Result<CanopyElements, CommandError> {
                let point = point.as_ref().ok_or_else(|| {
                    CommandError::invalid_argument(format!("align requires `{name}`"))
                })?;
                if point.x.is_some() || point.y.is_some() {
                    return Err(CommandError::invalid_argument(format!(
                        "align `{name}` takes elements (ref, selector, role+name or text), not x/y"
                    )));
                }
                elements_of(
                    &point.reference,
                    point.revision,
                    &point.selector,
                    &point.text,
                    &point.role,
                    &point.name,
                    &format!("align {name}"),
                )
            };
        let axis = match self.axis.as_deref() {
            Some("x") => AlignAxis::X,
            Some("y") => AlignAxis::Y,
            Some(other) => {
                return Err(CommandError::invalid_argument(format!(
                    "align axis must be x or y, not {other:?}"
                )));
            }
            None => {
                return Err(CommandError::invalid_argument(
                    "align requires axis (x compares horizontal positions, y vertical)",
                ));
            }
        };
        let mode = match self.mode.as_deref() {
            None | Some("center") => AlignMode::Center,
            Some("start") => AlignMode::Start,
            Some("end") => AlignMode::End,
            Some(other) => {
                return Err(CommandError::invalid_argument(format!(
                    "align mode must be center, start or end, not {other:?}"
                )));
            }
        };
        let tolerance = match self.tolerance {
            None => None,
            Some(value) if value.is_finite() && (0.0..=1_000.0).contains(&value) => Some(value),
            Some(_) => {
                return Err(CommandError::invalid_argument(
                    "align tolerance must be 0..=1000 px",
                ));
            }
        };
        if self.assert && tolerance.is_none() {
            return Err(CommandError::invalid_argument(
                "align assert requires tolerance (CSS px)",
            ));
        }
        Ok(CanopyRequest::Align {
            from: side(&self.from, "from")?,
            to: side(&self.to, "to")?,
            axis,
            mode,
            tolerance,
            limit: bounded_u32(
                self.limit,
                DEFAULT_CANOPY_FIND_LIMIT,
                MAX_CANOPY_FIND_LIMIT,
                "limit",
            )?,
            assert: self.assert,
        })
    }

    fn parse_ruler(&self) -> Result<CanopyRequest, CommandError> {
        let op = self.verb.as_deref().unwrap_or("add");
        let only_id = |request: CanopyRequest| -> Result<CanopyRequest, CommandError> {
            if self.from.is_some()
                || self.to.is_some()
                || self.color.is_some()
                || self.label.is_some()
                || self.anchor.is_some()
                || self.persist
            {
                return Err(CommandError::invalid_argument(format!(
                    "ruler {op} takes no geometry or style"
                )));
            }
            Ok(request)
        };
        match op {
            "add" => {
                if self.id.is_some() {
                    return Err(CommandError::invalid_argument("ruler add assigns the id"));
                }
                Ok(CanopyRequest::RulerAdd {
                    from: xy(&self.from, "from")?,
                    to: xy(&self.to, "to")?,
                    anchor: CanopyAnchor::parse(self.anchor.as_deref())?,
                    color: self.color.as_deref().map(parse_canopy_color).transpose()?,
                    label: self
                        .label
                        .as_deref()
                        .map(|l| bounded_text(l, MAX_CANOPY_LABEL_CHARS, "label"))
                        .transpose()?,
                    persist: self.persist,
                })
            }
            "list" if self.id.is_none() => only_id(CanopyRequest::RulerList),
            "clear" if self.id.is_none() => only_id(CanopyRequest::RulerClear),
            "remove" => {
                let id = self
                    .id
                    .clone()
                    .ok_or_else(|| CommandError::invalid_argument("ruler remove requires id"))?;
                only_id(CanopyRequest::RulerRemove(id))
            }
            "list" | "clear" => Err(CommandError::invalid_argument(format!(
                "ruler {op} takes no id"
            ))),
            other => Err(CommandError::invalid_argument(format!(
                "ruler verb must be add, list, remove or clear, not {other:?}"
            ))),
        }
    }

    fn parse_find(&self) -> Result<CanopyRequest, CommandError> {
        let query = match (&self.selector, &self.text, &self.role) {
            (Some(value), None, None) => FindQuery::Selector(selector(value)?),
            (None, Some(text), None) => {
                let text = text.trim();
                if text.is_empty() {
                    return Err(CommandError::invalid_argument("find text cannot be empty"));
                }
                FindQuery::Text(bounded_text(text, MAX_CANOPY_TEXT_CHARS, "text")?)
            }
            (None, None, Some(role)) => FindQuery::Role {
                role: bounded_text(role.trim(), 64, "role")?,
                name: self
                    .name
                    .as_deref()
                    .map(|n| bounded_text(n, MAX_CANOPY_LABEL_CHARS, "name"))
                    .transpose()?,
            },
            _ => {
                return Err(CommandError::invalid_argument(
                    "find requires exactly one of selector, text or role",
                ));
            }
        };
        if self.name.is_some() && !matches!(query, FindQuery::Role { .. }) {
            return Err(CommandError::invalid_argument("name only applies to role"));
        }
        Ok(CanopyRequest::Find {
            query,
            limit: bounded_u32(
                self.limit,
                DEFAULT_CANOPY_FIND_LIMIT,
                MAX_CANOPY_FIND_LIMIT,
                "limit",
            )?,
            highlight: self.highlight,
            frames: self.frames,
        })
    }

    fn parse_grid(&self) -> Result<CanopyRequest, CommandError> {
        let on = on_off(self.on);
        let configured = self.size.is_some()
            || self.color.is_some()
            || self.columns.is_some()
            || self.gutter.is_some()
            || self.max_width.is_some()
            || self.margin.is_some();
        if !on {
            if configured {
                return Err(CommandError::invalid_argument("grid off takes no options"));
            }
            return Ok(CanopyRequest::Grid {
                on: false,
                config: None,
            });
        }
        if !configured {
            return Ok(CanopyRequest::Grid {
                on: true,
                config: None,
            });
        }
        let mut grid = CanopyGrid::default();
        if let Some(size) = self.size {
            if !(2.0..=512.0).contains(&size) {
                return Err(CommandError::invalid_argument("grid size must be 2..=512"));
            }
            grid.size = size;
        }
        grid.color = self.color.as_deref().map(parse_canopy_color).transpose()?;
        if let Some(columns) = self.columns {
            if !(1..=24).contains(&columns) {
                return Err(CommandError::invalid_argument(
                    "grid columns must be 1..=24",
                ));
            }
            grid.columns = Some(columns);
        }
        if let Some(gutter) = self.gutter {
            if !(0.0..=200.0).contains(&gutter) {
                return Err(CommandError::invalid_argument(
                    "grid gutter must be 0..=200",
                ));
            }
            grid.gutter = gutter;
        }
        if let Some(max_width) = self.max_width {
            if !(100.0..=10_000.0).contains(&max_width) {
                return Err(CommandError::invalid_argument(
                    "grid maxWidth must be 100..=10000",
                ));
            }
            grid.max_width = Some(max_width);
        }
        if let Some(margin) = self.margin {
            if !(0.0..=500.0).contains(&margin) {
                return Err(CommandError::invalid_argument(
                    "grid margin must be 0..=500",
                ));
            }
            grid.margin = margin;
        }
        if grid.columns.is_none() && (self.gutter.is_some() || self.max_width.is_some()) {
            return Err(CommandError::invalid_argument(
                "grid gutter/maxWidth require columns",
            ));
        }
        Ok(CanopyRequest::Grid {
            on: true,
            config: Some(grid),
        })
    }

    fn parse_draw(&self) -> Result<CanopyRequest, CommandError> {
        let op = self.verb.as_deref().unwrap_or("add");
        let bare =
            |request: CanopyRequest, id_allowed: bool| -> Result<CanopyRequest, CommandError> {
                let mut probe = self.clone();
                probe.verb = None;
                probe.action = "draw".into();
                probe.space = String::new();
                probe.lease = None;
                probe.as_var = None;
                if id_allowed {
                    probe.id = None;
                }
                if probe
                    != (CanopyQuery {
                        action: "draw".into(),
                        ..Default::default()
                    })
                {
                    return Err(CommandError::invalid_argument(format!(
                        "draw {op} takes {}",
                        if id_allowed {
                            "only id"
                        } else {
                            "no parameters"
                        }
                    )));
                }
                Ok(request)
            };
        match op {
            "add" => {
                if self.id.is_some() {
                    return Err(CommandError::invalid_argument("draw add assigns the id"));
                }
                let kind =
                    ShapeKind::parse(self.shape.as_deref().ok_or_else(|| {
                        CommandError::invalid_argument("draw add requires shape")
                    })?)?;
                Ok(CanopyRequest::DrawAdd(self.shape_spec(kind)?))
            }
            "list" => bare(CanopyRequest::DrawList, false),
            "undo" => bare(CanopyRequest::DrawUndo, false),
            "clear" => bare(CanopyRequest::DrawClear, false),
            "remove" => {
                let id = self
                    .id
                    .clone()
                    .ok_or_else(|| CommandError::invalid_argument("draw remove requires id"))?;
                bare(CanopyRequest::DrawRemove(id), true)
            }
            other => Err(CommandError::invalid_argument(format!(
                "draw verb must be add, list, remove, undo or clear, not {other:?}"
            ))),
        }
    }

    fn shape_spec(&self, kind: ShapeKind) -> Result<ShapeSpec, CommandError> {
        let anchor = CanopyAnchor::parse(self.anchor.as_deref())?;
        let has_box = self.width.is_some() || self.height.is_some();
        let has_xy = self.x.is_some() || self.y.is_some();
        let element = self.reference.is_some() || self.selector.is_some();
        let segment = self.from.is_some() || self.to.is_some();
        let reject = |what: &str| {
            Err(CommandError::invalid_argument(
                format!("shape {kind:?} does not take {what}").to_lowercase(),
            ))
        };
        if self.revision.is_some() && self.reference.is_none() {
            return Err(CommandError::invalid_argument("revision requires a ref"));
        }
        if let Some(reference) = &self.reference {
            validate_reference(reference)?;
        }
        if self.reference.is_some() && self.selector.is_some() {
            return Err(CommandError::invalid_argument(
                "use ref or selector, not both",
            ));
        }
        let point = |name: &str| -> Result<[f64; 2], CommandError> {
            match (self.x, self.y) {
                (Some(x), Some(y)) => Ok([coordinate(x, "x")?, coordinate(y, "y")?]),
                _ => Err(CommandError::invalid_argument(format!(
                    "{name} requires x and y"
                ))),
            }
        };
        let geometry = match kind {
            ShapeKind::Rect | ShapeKind::Ellipse | ShapeKind::Highlight => {
                if segment || self.points.is_some() {
                    return reject("from/to/points");
                }
                if element {
                    if has_box || has_xy {
                        return Err(CommandError::invalid_argument(
                            "an element shape takes ref/selector or x/y/width/height, not both",
                        ));
                    }
                    if anchor == CanopyAnchor::Viewport {
                        return Err(CommandError::invalid_argument(
                            "an element shape follows its element; omit anchor",
                        ));
                    }
                    ShapeGeometry::Element
                } else {
                    let [x, y] = point("box shape")?;
                    let (Some(w), Some(h)) = (self.width, self.height) else {
                        return Err(CommandError::invalid_argument(
                            "box shape requires width and height (or ref/selector)",
                        ));
                    };
                    ShapeGeometry::Box {
                        x,
                        y,
                        w: length(w, "width")?,
                        h: length(h, "height")?,
                    }
                }
            }
            ShapeKind::Line | ShapeKind::Arrow => {
                if element || has_box || has_xy || self.points.is_some() {
                    return reject("ref/selector/x/y/width/height/points");
                }
                let [x1, y1] = xy(&self.from, "from")?;
                let [x2, y2] = xy(&self.to, "to")?;
                ShapeGeometry::Segment { x1, y1, x2, y2 }
            }
            ShapeKind::Text => {
                if element || has_box || segment || self.points.is_some() {
                    return reject("ref/selector/width/height/from/to/points");
                }
                let [x, y] = point("text")?;
                ShapeGeometry::Point { x, y }
            }
            ShapeKind::Marker => {
                if element || has_box || has_xy || segment {
                    return reject("ref/selector/x/y/width/height/from/to");
                }
                let points = self.points.clone().unwrap_or_default();
                if !(2..=MAX_CANOPY_MARKER_POINTS).contains(&points.len()) {
                    return Err(CommandError::invalid_argument(format!(
                        "marker requires 2..={MAX_CANOPY_MARKER_POINTS} points"
                    )));
                }
                for [x, y] in &points {
                    coordinate(*x, "points")?;
                    coordinate(*y, "points")?;
                }
                ShapeGeometry::Points { points }
            }
        };
        let text = match (kind, &self.text) {
            (ShapeKind::Text, Some(text)) if !text.trim().is_empty() => {
                Some(bounded_text(text, MAX_CANOPY_TEXT_CHARS, "text")?)
            }
            (ShapeKind::Text, _) => {
                return Err(CommandError::invalid_argument("text shape requires text"));
            }
            (_, Some(_)) => return reject("text (use label)"),
            (_, None) => None,
        };
        let stroke_width = match self.stroke_width {
            None => kind.default_stroke(),
            Some(width) if (0.5..=32.0).contains(&width) => width,
            Some(_) => {
                return Err(CommandError::invalid_argument(
                    "strokeWidth must be 0.5..=32",
                ));
            }
        };
        let opacity = match self.opacity {
            None => 1.0,
            Some(value) if (0.05..=1.0).contains(&value) => value,
            Some(_) => {
                return Err(CommandError::invalid_argument("opacity must be 0.05..=1"));
            }
        };
        let fill = match self.fill.as_deref() {
            None => None,
            Some("none") => Some("none".to_string()),
            Some(value) => Some(parse_canopy_color(value)?),
        };
        if fill.is_some() && matches!(kind, ShapeKind::Line | ShapeKind::Arrow | ShapeKind::Marker)
        {
            return reject("fill");
        }
        let step = match self.step {
            None => None,
            Some(step) if (1..=MAX_CANOPY_STEP).contains(&step) => Some(step),
            Some(_) => {
                return Err(CommandError::invalid_argument(format!(
                    "step must be 1..={MAX_CANOPY_STEP}"
                )));
            }
        };
        if self.persist && self.reference.is_some() {
            return Err(CommandError::invalid_argument(
                "a ref belongs to one document and cannot persist across navigation; \
                 anchor it with a selector",
            ));
        }
        Ok(ShapeSpec {
            kind,
            anchor,
            geometry,
            reference: self.reference.clone(),
            selector: self.selector.as_deref().map(selector).transpose()?,
            color: self.color.as_deref().map(parse_canopy_color).transpose()?,
            stroke_width,
            fill,
            opacity,
            label: self
                .label
                .as_deref()
                .map(|l| bounded_text(l, MAX_CANOPY_LABEL_CHARS, "label"))
                .transpose()?,
            step,
            text,
            persist: self.persist,
        })
    }

    pub fn validate(&self) -> Result<(), CommandError> {
        self.parse().map(|_| ())
    }

    /// Lease gating of the `canopy` command: only actions that change the overlay. An
    /// invalid query is not gated (validation answers first).
    pub fn requires_lease(&self) -> bool {
        self.parse().is_ok_and(|request| request.is_mutating())
    }
}

/// Default overlay colors (theme tokens resolved by the adapter) per role.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanopyPalette {
    pub guide: String,
    pub measure: String,
    pub margin: String,
    pub padding: String,
    pub content: String,
    pub annotation: String,
    pub label_background: String,
    pub label_text: String,
}

/// Per-space overlay state, owned by the host (never by the page).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CanopyState {
    /// Content layers hidden with `disable` (visible otherwise).
    hidden: BTreeSet<CanopyTool>,
    grid: Option<CanopyGrid>,
    grid_on: bool,
    page_rulers: bool,
    xray: Option<u32>,
    breakpoints: bool,
    /// Breakpoint widths (px) of the current document, measured by the adapter.
    breakpoint_lines: Vec<f64>,
    rulers: Vec<CanopyRuler>,
    shapes: Vec<CanopyShape>,
    /// Transient page-side highlights (inspect/find/measure) exist in the document.
    marks: bool,
    next_shape: u64,
    next_ruler: u64,
    /// Ids of added shapes, newest last (for `undo`).
    history: Vec<String>,
}

/// What the adapter must do after [`CanopyState::apply`].
#[derive(Debug, Clone, PartialEq)]
pub struct CanopyEffect {
    /// The result to return (merged with page data by the adapter when it probes).
    pub result: Value,
    /// The scene changed: re-render it in the page.
    pub render: bool,
    /// Page-side transient marks must be removed.
    pub clear_marks: bool,
}

impl CanopyState {
    pub fn is_idle(&self) -> bool {
        !self.grid_on
            && !self.page_rulers
            && self.xray.is_none()
            && !self.breakpoints
            && self.rulers.is_empty()
            && self.shapes.is_empty()
            && !self.marks
    }

    fn visible(&self, tool: CanopyTool) -> bool {
        match tool {
            CanopyTool::Grid => self.grid_on,
            CanopyTool::PageRulers => self.page_rulers,
            CanopyTool::Xray => self.xray.is_some(),
            CanopyTool::Breakpoints => self.breakpoints,
            content => !self.hidden.contains(&content),
        }
    }

    /// Layers currently drawing something.
    pub fn active(&self) -> Vec<CanopyTool> {
        CANOPY_TOOLS
            .into_iter()
            .filter(|tool| match tool {
                CanopyTool::Rulers => self.visible(*tool) && !self.rulers.is_empty(),
                CanopyTool::Drawings => self.visible(*tool) && !self.shapes.is_empty(),
                CanopyTool::Marks => self.visible(*tool) && self.marks,
                _ => self.visible(*tool),
            })
            .collect()
    }

    pub fn shapes(&self) -> &[CanopyShape] {
        &self.shapes
    }

    pub fn rulers(&self) -> &[CanopyRuler] {
        &self.rulers
    }

    /// Page-side marks were drawn (inspect/find/measure with highlight/draw).
    pub fn note_marks(&mut self) {
        self.marks = true;
    }

    pub fn status(&self) -> Value {
        let persisted_rulers = self.rulers.iter().filter(|r| r.persist).count();
        let persisted_shapes = self.shapes.iter().filter(|s| s.persist).count();
        json!({
            "active": self.active().iter().map(|t| t.as_str()).collect::<Vec<_>>(),
            "layers": {
                "grid": {"on": self.grid_on, "config": self.grid.clone().unwrap_or_default()},
                "pageRulers": {"on": self.page_rulers},
                "xray": {"on": self.xray.is_some(), "maxElements": self.xray},
                "breakpoints": {"on": self.breakpoints},
                "rulers": {"visible": self.visible(CanopyTool::Rulers), "count": self.rulers.len()},
                "drawings": {"visible": self.visible(CanopyTool::Drawings), "count": self.shapes.len()},
                "marks": {"visible": self.visible(CanopyTool::Marks), "present": self.marks},
            },
            "persisted": {"rulers": persisted_rulers, "drawings": persisted_shapes},
        })
    }

    /// The scene the page runtime renders. Marks are page-side and not part of it.
    pub fn scene(&self, palette: &CanopyPalette) -> Value {
        let visible: Map<String, Value> = CANOPY_TOOLS
            .into_iter()
            .map(|tool| (tool.as_str().to_string(), json!(self.visible(tool))))
            .collect();
        json!({
            "v": CANOPY_RUNTIME_VERSION,
            "palette": palette,
            "visible": visible,
            "grid": if self.grid_on { json!(self.grid.clone().unwrap_or_default()) } else { Value::Null },
            "pageRulers": self.page_rulers,
            "xray": self.xray.map(|max| json!({"maxElements": max})),
            "breakpoints": if self.breakpoints { json!(self.breakpoint_lines) } else { Value::Null },
            "rulers": self.rulers.iter().map(CanopyRuler::to_json).collect::<Vec<_>>(),
            "shapes": self.shapes,
        })
    }

    /// A new document: drop what was not persisted (and what belongs to the old document).
    /// Tool layers (grid, page rulers, X-Ray, breakpoints) stay on.
    pub fn on_navigation(&mut self) {
        self.rulers.retain(|ruler| ruler.persist);
        self.shapes
            .retain(|shape| shape.persist && shape.reference.is_none());
        let shapes = &self.shapes;
        self.history.retain(|id| shapes.iter().any(|s| &s.id == id));
        self.marks = false;
        self.breakpoint_lines.clear();
    }

    /// Breakpoint widths of the current document (shown while the layer is on).
    pub fn set_breakpoint_lines(&mut self, lines: Vec<f64>) {
        self.breakpoint_lines = lines;
    }

    pub fn breakpoints_on(&self) -> bool {
        self.breakpoints
    }

    pub fn xray_budget(&self) -> Option<u32> {
        self.xray
    }

    /// The scene must be pushed to a fresh document after navigation.
    pub fn needs_replay(&self) -> bool {
        self.grid_on
            || self.page_rulers
            || self.xray.is_some()
            || self.breakpoints
            || !self.rulers.is_empty()
            || !self.shapes.is_empty()
    }

    fn effect(result: Value, render: bool, clear_marks: bool) -> CanopyEffect {
        CanopyEffect {
            result,
            render,
            clear_marks,
        }
    }

    /// Apply a state-only request. Page-reading requests (inspect, measure, color, font,
    /// find, cssGrid, breakpoints, viewport, page, xray summary, laser) return `None`: the
    /// adapter probes the page for them.
    pub fn apply(
        &mut self,
        request: &CanopyRequest,
        palette: &CanopyPalette,
    ) -> Result<Option<CanopyEffect>, CommandError> {
        Ok(Some(match request {
            CanopyRequest::Status => Self::effect(self.status(), false, false),
            CanopyRequest::Enable(tools) => {
                for tool in tools {
                    match tool {
                        CanopyTool::Grid => self.grid_on = true,
                        CanopyTool::PageRulers => self.page_rulers = true,
                        CanopyTool::Xray => {
                            self.xray.get_or_insert(DEFAULT_CANOPY_XRAY_ELEMENTS);
                        }
                        CanopyTool::Breakpoints => self.breakpoints = true,
                        content => {
                            self.hidden.remove(content);
                        }
                    }
                }
                Self::effect(self.status(), true, false)
            }
            CanopyRequest::Disable(tools) => {
                let mut clear_marks = false;
                for tool in tools {
                    match tool {
                        CanopyTool::Grid => self.grid_on = false,
                        CanopyTool::PageRulers => self.page_rulers = false,
                        CanopyTool::Xray => self.xray = None,
                        CanopyTool::Breakpoints => self.breakpoints = false,
                        CanopyTool::Marks => {
                            self.hidden.insert(CanopyTool::Marks);
                            clear_marks = self.marks;
                            self.marks = false;
                        }
                        content => {
                            self.hidden.insert(*content);
                        }
                    }
                }
                Self::effect(self.status(), true, clear_marks)
            }
            CanopyRequest::Reset(tools) => {
                let all = tools.is_none();
                let tools = tools.clone().unwrap_or_else(|| CANOPY_TOOLS.to_vec());
                let mut clear_marks = false;
                for tool in &tools {
                    match tool {
                        CanopyTool::Grid => {
                            self.grid_on = false;
                            self.grid = None;
                        }
                        CanopyTool::PageRulers => self.page_rulers = false,
                        CanopyTool::Xray => self.xray = None,
                        CanopyTool::Breakpoints => self.breakpoints = false,
                        CanopyTool::Rulers => self.rulers.clear(),
                        CanopyTool::Drawings => {
                            self.shapes.clear();
                            self.history.clear();
                        }
                        CanopyTool::Marks => {
                            clear_marks = true;
                            self.marks = false;
                        }
                    }
                    if tool.is_content() {
                        self.hidden.remove(tool);
                    }
                }
                if all {
                    *self = Self {
                        next_shape: self.next_shape,
                        next_ruler: self.next_ruler,
                        ..Self::default()
                    };
                }
                Self::effect(self.status(), true, clear_marks)
            }
            CanopyRequest::RulerAdd {
                from,
                to,
                anchor,
                color,
                label,
                persist,
            } => {
                if self.rulers.len() >= MAX_CANOPY_RULERS {
                    return Err(canopy_limit("rulers", MAX_CANOPY_RULERS));
                }
                self.next_ruler += 1;
                let ruler = CanopyRuler {
                    id: format!("u{}", self.next_ruler),
                    from: *from,
                    to: *to,
                    anchor: *anchor,
                    color: color.clone().unwrap_or_else(|| palette.measure.clone()),
                    label: label.clone(),
                    persist: *persist,
                };
                let result = json!({"ruler": ruler.to_json(), "count": self.rulers.len() + 1});
                self.rulers.push(ruler);
                Self::effect(result, true, false)
            }
            CanopyRequest::RulerList => Self::effect(
                json!({"rulers": self.rulers.iter().map(CanopyRuler::to_json).collect::<Vec<_>>()}),
                false,
                false,
            ),
            CanopyRequest::RulerRemove(id) => {
                let before = self.rulers.len();
                self.rulers.retain(|ruler| &ruler.id != id);
                if self.rulers.len() == before {
                    return Err(CommandError::new(
                        "CANOPY_NOT_FOUND",
                        format!("no ruler {id:?}"),
                    ));
                }
                Self::effect(
                    json!({"removed": id, "count": self.rulers.len()}),
                    true,
                    false,
                )
            }
            CanopyRequest::RulerClear => {
                let removed = self.rulers.len();
                self.rulers.clear();
                Self::effect(json!({"removed": removed, "count": 0}), true, false)
            }
            CanopyRequest::PageRulers(on) => {
                self.page_rulers = *on;
                Self::effect(json!({"pageRulers": on}), true, false)
            }
            CanopyRequest::Grid { on, config } => {
                self.grid_on = *on;
                if let Some(config) = config {
                    self.grid = Some(config.clone());
                }
                Self::effect(
                    json!({"grid": {"on": on, "config": self.grid.clone().unwrap_or_default()}}),
                    true,
                    false,
                )
            }
            CanopyRequest::Xray { on: false, .. } => {
                self.xray = None;
                Self::effect(json!({"xray": {"on": false}}), true, false)
            }
            CanopyRequest::Breakpoints { draw: true } => {
                self.breakpoints = true;
                return Ok(None);
            }
            CanopyRequest::DrawAdd(spec) => {
                if self.shapes.len() >= MAX_CANOPY_SHAPES {
                    return Err(canopy_limit("shapes", MAX_CANOPY_SHAPES));
                }
                self.next_shape += 1;
                let id = format!("d{}", self.next_shape);
                let default_color = match spec.kind {
                    ShapeKind::Highlight | ShapeKind::Marker | ShapeKind::Text => {
                        palette.annotation.clone()
                    }
                    _ => palette.measure.clone(),
                };
                let shape = CanopyShape {
                    id: id.clone(),
                    kind: spec.kind,
                    anchor: spec.anchor,
                    geometry: spec.geometry.clone(),
                    reference: spec.reference.clone(),
                    selector: spec.selector.clone(),
                    color: spec.color.clone().unwrap_or(default_color),
                    stroke_width: spec.stroke_width,
                    fill: spec.fill.clone(),
                    opacity: spec.opacity,
                    label: spec.label.clone(),
                    step: spec.step,
                    text: spec.text.clone(),
                    persist: spec.persist,
                };
                let result = json!({"shape": shape, "count": self.shapes.len() + 1});
                self.shapes.push(shape);
                self.history.push(id);
                Self::effect(result, true, false)
            }
            CanopyRequest::DrawList => Self::effect(
                json!({"shapes": self.shapes, "count": self.shapes.len()}),
                false,
                false,
            ),
            CanopyRequest::DrawRemove(id) => {
                let before = self.shapes.len();
                self.shapes.retain(|shape| &shape.id != id);
                if self.shapes.len() == before {
                    return Err(CommandError::new(
                        "CANOPY_NOT_FOUND",
                        format!("no shape {id:?}"),
                    ));
                }
                self.history.retain(|entry| entry != id);
                Self::effect(
                    json!({"removed": id, "count": self.shapes.len()}),
                    true,
                    false,
                )
            }
            CanopyRequest::DrawUndo => {
                let Some(id) = self.history.pop() else {
                    return Err(CommandError::new("CANOPY_NOT_FOUND", "nothing to undo"));
                };
                self.shapes.retain(|shape| shape.id != id);
                Self::effect(
                    json!({"removed": id, "count": self.shapes.len()}),
                    true,
                    false,
                )
            }
            CanopyRequest::DrawClear => {
                let removed = self.shapes.len();
                self.shapes.clear();
                self.history.clear();
                Self::effect(json!({"removed": removed, "count": 0}), true, false)
            }
            _ => return Ok(None),
        }))
    }

    /// `xray on` keeps its element budget in the state (the summary comes from the page).
    pub fn set_xray(&mut self, max_elements: u32) {
        self.xray = Some(max_elements);
    }

    /// Undo a shape that the page could not resolve (element shape with a missing target).
    pub fn drop_shape(&mut self, id: &str) {
        self.shapes.retain(|shape| shape.id != id);
        self.history.retain(|entry| entry != id);
    }
}

fn canopy_limit(what: &str, max: usize) -> CommandError {
    CommandError::new(
        "CANOPY_LIMIT",
        format!("at most {max} {what} per space; remove some first"),
    )
}

/// `capabilities.canopy`.
pub fn canopy_capability() -> Value {
    json!({
        "origin": "Canopy Ruler (MIT, Gustavo Gutiérrez), ported natively",
        "actions": CANOPY_ACTIONS,
        "tools": CANOPY_TOOLS.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
        "shapes": ["rect","ellipse","line","arrow","text","marker","highlight"],
        "anchors": ["document","viewport"],
        "limits": {
            "shapes": MAX_CANOPY_SHAPES,
            "rulers": MAX_CANOPY_RULERS,
            "findLimit": MAX_CANOPY_FIND_LIMIT,
            "xrayElements": MAX_CANOPY_XRAY_ELEMENTS,
            "palette": MAX_CANOPY_PALETTE,
            "markerPoints": MAX_CANOPY_MARKER_POINTS,
            "textChars": MAX_CANOPY_TEXT_CHARS,
            "laserMs": MAX_CANOPY_LASER_MS,
        },
        "overlay": {
            "isolation": "closed-shadow-root",
            "pointerEvents": "none",
            "pageDomMutations": "one host element on <html>",
            "excludedFrom": ["snapshot","text","html","meta","wait","refs","hitTest"],
            "visibleIn": ["screenshot","record","evidence"],
            "persistence": "tool layers survive navigation; rulers/shapes only with persist:true",
            "frames": "top document and same-origin iframes; cross-origin refs: UNSUPPORTED_FRAME",
        },
        "color": "host OSR frame pixel",
        "font": "DevTools CSS.getPlatformFontsForNode (rendered = platform font name; for a variable font, its default instance name) + matching: @font-face candidates, the face CSS font matching selects, variable, Chromium bold/italic synthesis",
        "style": canopy_style_capability(),
        "align": {
            "axes": ["x", "y"],
            "modes": ["center", "start", "end"],
            "pairing": "one from vs every to, or equal counts by index",
            "limit": {"default": DEFAULT_CANOPY_FIND_LIMIT, "max": MAX_CANOPY_FIND_LIMIT},
            "assert": "with tolerance: EXPECT_FAILED when a pair is out of tolerance; a missing side stays NO_MATCH",
            "finding": "with tolerance: a structured finding (spec 043) and the re-runnable check",
        },
        "compare": {
            "reads": ["style", "align"],
            "spaces": {"min": MIN_COMPARE_SPACES, "max": MAX_COMPARE_SPACES},
            "statuses": ["ok", "notFound", "ambiguous", "error"],
            "locators": "selector, text or role (+ name); refs belong to one space",
            "readOnly": true,
        },
        "runtimeVersion": CANOPY_RUNTIME_VERSION,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(value: Value) -> CanopyQuery {
        serde_json::from_value(value).expect("wire query")
    }

    fn parse(value: Value) -> Result<CanopyRequest, CommandError> {
        query(value).parse()
    }

    fn palette() -> CanopyPalette {
        CanopyPalette {
            guide: "#285f99".into(),
            measure: "#b23c35".into(),
            margin: "#d6ae60".into(),
            padding: "#236f7a".into(),
            content: "#285f99".into(),
            annotation: "#d6ae60".into(),
            label_background: "#172a30".into(),
            label_text: "#f6f8f7".into(),
        }
    }

    #[test]
    fn s015_actions_parse_and_unknown_is_rejected() {
        assert_eq!(
            parse(json!({"action":"status"})).unwrap(),
            CanopyRequest::Status
        );
        let error = parse(json!({"action":"zoom"})).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(
            serde_json::from_value::<CanopyQuery>(json!({"action":"status","bogus":1})).is_err()
        );
    }

    #[test]
    fn s015_targets_need_exactly_one_form() {
        assert!(matches!(
            parse(json!({"action":"inspect","ref":"r3"})).unwrap(),
            CanopyRequest::Inspect {
                target: CanopyTarget::Ref { .. },
                highlight: false
            }
        ));
        assert!(matches!(
            parse(json!({"action":"inspect","x":10,"y":20})).unwrap(),
            CanopyRequest::Inspect {
                target: CanopyTarget::Point { .. },
                ..
            }
        ));
        assert!(parse(json!({"action":"inspect"})).is_err());
        assert!(parse(json!({"action":"inspect","ref":"r1","selector":"a"})).is_err());
        assert!(parse(json!({"action":"inspect","x":1})).is_err());
        assert!(parse(json!({"action":"inspect","selector":"  "})).is_err());
        assert!(parse(json!({"action":"inspect","selector":"a","revision":2})).is_err());
        // font and cssGrid need an element, not a point.
        assert!(parse(json!({"action":"font","x":1,"y":2})).is_err());
        assert!(parse(json!({"action":"font","selector":"h1"})).is_ok());
    }

    #[test]
    fn s015_fields_an_action_ignores_are_rejected() {
        let error = parse(json!({"action":"viewport","selector":"a"})).unwrap_err();
        assert!(error.message.contains("selector"), "{}", error.message);
        assert!(parse(json!({"action":"inspect","ref":"r1","verb":"on"})).is_err());
        assert!(parse(json!({"action":"grid","shape":"rect"})).is_err());
    }

    #[test]
    fn s015_measure_takes_two_targets() {
        let request = parse(json!({
            "action":"measure","from":{"ref":"r1"},"to":{"x":5,"y":6},"draw":true
        }))
        .unwrap();
        assert!(request.is_mutating());
        assert!(parse(json!({"action":"measure","from":{"ref":"r1"}})).is_err());
        assert!(
            parse(json!({"action":"measure","from":{"ref":"r1","x":1,"y":1},"to":{"ref":"r2"}}))
                .is_err()
        );
    }

    #[test]
    fn s015_lease_gates_only_mutating_actions() {
        for (value, gated) in [
            (json!({"action":"status"}), false),
            (json!({"action":"inspect","ref":"r1"}), false),
            (
                json!({"action":"inspect","ref":"r1","highlight":true}),
                true,
            ),
            (json!({"action":"find","selector":"a"}), false),
            (
                json!({"action":"find","selector":"a","highlight":true}),
                true,
            ),
            (json!({"action":"color","x":1,"y":1}), false),
            (json!({"action":"viewport"}), false),
            (json!({"action":"page"}), false),
            (json!({"action":"breakpoints"}), false),
            (json!({"action":"breakpoints","draw":true}), true),
            (json!({"action":"draw","verb":"list"}), false),
            (json!({"action":"ruler","verb":"list"}), false),
            (json!({"action":"grid"}), true),
            (json!({"action":"enable","tools":["grid"]}), true),
            (json!({"action":"reset"}), true),
            (json!({"action":"laser","x":1,"y":1}), true),
            (
                json!({"action":"draw","shape":"rect","x":1,"y":1,"width":2,"height":2}),
                true,
            ),
        ] {
            assert_eq!(query(value.clone()).requires_lease(), gated, "{value}");
        }
    }

    #[test]
    fn s015_grid_options_are_bounded() {
        assert_eq!(
            parse(json!({"action":"grid"})).unwrap(),
            CanopyRequest::Grid {
                on: true,
                config: None
            }
        );
        let CanopyRequest::Grid { config: Some(grid), .. } =
            parse(json!({"action":"grid","size":4,"columns":12,"gutter":24,"maxWidth":1200,"color":"#FF0000"})).unwrap()
        else {
            panic!("configured grid");
        };
        assert_eq!(grid.columns, Some(12));
        assert_eq!(grid.color.as_deref(), Some("#ff0000"));
        assert!(parse(json!({"action":"grid","size":1})).is_err());
        assert!(parse(json!({"action":"grid","columns":30})).is_err());
        assert!(parse(json!({"action":"grid","gutter":8})).is_err());
        assert!(parse(json!({"action":"grid","on":false,"size":8})).is_err());
        assert!(parse(json!({"action":"grid","color":"red"})).is_err());
    }

    #[test]
    fn s015_draw_shapes_validate_geometry() {
        assert!(
            parse(json!({"action":"draw","shape":"rect","x":1,"y":2,"width":3,"height":4})).is_ok()
        );
        assert!(parse(json!({"action":"draw","shape":"rect","x":1,"y":2})).is_err());
        assert!(
            parse(json!({"action":"draw","shape":"rect","x":1,"y":2,"width":0,"height":4}))
                .is_err()
        );
        assert!(
            parse(json!({"action":"draw","shape":"arrow","from":{"x":0,"y":0},"to":{"x":5,"y":5}}))
                .is_ok()
        );
        assert!(
            parse(json!({"action":"draw","shape":"arrow","from":{"ref":"r1"},"to":{"x":5,"y":5}}))
                .is_err()
        );
        assert!(parse(json!({"action":"draw","shape":"text","x":1,"y":1})).is_err());
        assert!(parse(json!({"action":"draw","shape":"text","x":1,"y":1,"text":"Hola"})).is_ok());
        assert!(parse(json!({"action":"draw","shape":"marker","points":[[0,0]]})).is_err());
        assert!(parse(json!({"action":"draw","shape":"marker","points":[[0,0],[3,4]]})).is_ok());
        assert!(parse(json!({"action":"draw","shape":"line","from":{"x":0,"y":0},"to":{"x":1,"y":1},"fill":"#fff"})).is_err());
        assert!(parse(json!({"action":"draw","shape":"star"})).is_err());
        assert!(
            parse(json!({"action":"draw","shape":"rect","x":1e9,"y":0,"width":1,"height":1}))
                .is_err()
        );
        assert!(parse(json!({"action":"draw","shape":"rect","x":1,"y":1,"width":1,"height":1,"strokeWidth":40})).is_err());
        assert!(parse(json!({"action":"draw","verb":"remove"})).is_err());
        assert!(parse(json!({"action":"draw","verb":"undo","shape":"rect"})).is_err());
        assert!(parse(json!({"action":"draw","verb":"remove","id":"d1"})).is_ok());
    }

    #[test]
    fn s015_highlight_anchors_to_an_element_and_refs_never_persist() {
        let CanopyRequest::DrawAdd(spec) =
            parse(json!({"action":"highlight","ref":"r4","label":"Paso 1","step":1})).unwrap()
        else {
            panic!("highlight is a shape");
        };
        assert_eq!(spec.kind, ShapeKind::Highlight);
        assert_eq!(spec.geometry, ShapeGeometry::Element);
        assert!(parse(json!({"action":"highlight","ref":"r4","persist":true})).is_err());
        assert!(parse(json!({"action":"highlight","selector":"h1","persist":true})).is_ok());
        assert!(parse(json!({"action":"highlight","ref":"r4","x":1,"y":1})).is_err());
        assert!(parse(json!({"action":"highlight","ref":"r4","step":0})).is_err());
        assert!(parse(json!({"action":"highlight","ref":"r4","anchor":"viewport"})).is_err());
    }

    #[test]
    fn s015_state_layers_coexist_and_disable_never_wipes() {
        let palette = palette();
        let mut state = CanopyState::default();
        assert!(state.is_idle());
        let ruler =
            parse(json!({"action":"ruler","from":{"x":0,"y":0},"to":{"x":30,"y":40}})).unwrap();
        let effect = state.apply(&ruler, &palette).unwrap().unwrap();
        assert_eq!(effect.result["ruler"]["id"], "u1");
        assert_eq!(effect.result["ruler"]["length"], 50.0);
        state
            .apply(
                &parse(json!({"action":"grid","size":10})).unwrap(),
                &palette,
            )
            .unwrap();
        state
            .apply(
                &parse(json!({"action":"draw","shape":"rect","x":1,"y":1,"width":5,"height":5}))
                    .unwrap(),
                &palette,
            )
            .unwrap();
        let active: Vec<&str> = state.active().iter().map(|t| t.as_str()).collect();
        assert_eq!(active, ["grid", "rulers", "drawings"]);
        state
            .apply(
                &parse(json!({"action":"disable","tools":["grid","rulers"]})).unwrap(),
                &palette,
            )
            .unwrap();
        assert_eq!(state.rulers().len(), 1, "disable hides, never deletes");
        assert_eq!(state.shapes().len(), 1);
        let active: Vec<&str> = state.active().iter().map(|t| t.as_str()).collect();
        assert_eq!(active, ["drawings"]);
        state
            .apply(
                &parse(json!({"action":"enable","tools":["grid","rulers"]})).unwrap(),
                &palette,
            )
            .unwrap();
        assert_eq!(
            state.status()["layers"]["grid"]["config"]["size"],
            10.0,
            "config kept"
        );
        let scene = state.scene(&palette);
        assert_eq!(scene["rulers"].as_array().unwrap().len(), 1);
        assert_eq!(scene["shapes"][0]["color"], "#b23c35");
    }

    #[test]
    fn s015_ids_undo_remove_and_limits() {
        let palette = palette();
        let mut state = CanopyState::default();
        let add = parse(json!({"action":"draw","shape":"text","x":1,"y":1,"text":"a"})).unwrap();
        for _ in 0..3 {
            state.apply(&add, &palette).unwrap();
        }
        let ids: Vec<&str> = state.shapes().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["d1", "d2", "d3"]);
        state
            .apply(
                &parse(json!({"action":"draw","verb":"remove","id":"d3"})).unwrap(),
                &palette,
            )
            .unwrap();
        let undo = state
            .apply(&CanopyRequest::DrawUndo, &palette)
            .unwrap()
            .unwrap();
        assert_eq!(undo.result["removed"], "d2", "undo skips removed shapes");
        assert_eq!(
            state
                .apply(
                    &parse(json!({"action":"draw","verb":"remove","id":"d9"})).unwrap(),
                    &palette
                )
                .unwrap_err()
                .code,
            "CANOPY_NOT_FOUND"
        );
        for _ in state.shapes().len()..MAX_CANOPY_SHAPES {
            state.apply(&add, &palette).unwrap();
        }
        assert_eq!(
            state.apply(&add, &palette).unwrap_err().code,
            "CANOPY_LIMIT"
        );
        // Ids are never reused after reset.
        state.apply(&CanopyRequest::Reset(None), &palette).unwrap();
        let effect = state.apply(&add, &palette).unwrap().unwrap();
        assert_ne!(effect.result["shape"]["id"], "d1");
    }

    #[test]
    fn s015_navigation_keeps_tools_and_persisted_content_only() {
        let palette = palette();
        let mut state = CanopyState::default();
        for value in [
            json!({"action":"grid"}),
            json!({"action":"ruler","from":{"x":0,"y":0},"to":{"x":1,"y":0}}),
            json!({"action":"ruler","from":{"x":0,"y":0},"to":{"x":1,"y":0},"persist":true}),
            json!({"action":"highlight","ref":"r2"}),
            json!({"action":"highlight","selector":"h1","persist":true}),
        ] {
            state.apply(&parse(value).unwrap(), &palette).unwrap();
        }
        state.note_marks();
        state.on_navigation();
        assert_eq!(state.rulers().len(), 1);
        assert_eq!(state.shapes().len(), 1);
        assert_eq!(state.shapes()[0].selector.as_deref(), Some("h1"));
        assert!(state.needs_replay());
        assert!(!state.active().contains(&CanopyTool::Marks));
        assert!(state.active().contains(&CanopyTool::Grid));
    }

    #[test]
    fn s015_reset_by_tool_and_disable_marks_clears_them() {
        let palette = palette();
        let mut state = CanopyState::default();
        state
            .apply(&parse(json!({"action":"grid"})).unwrap(), &palette)
            .unwrap();
        state
            .apply(
                &parse(json!({"action":"ruler","from":{"x":0,"y":0},"to":{"x":1,"y":0}})).unwrap(),
                &palette,
            )
            .unwrap();
        state.note_marks();
        let effect = state
            .apply(
                &parse(json!({"action":"disable","tools":["marks"]})).unwrap(),
                &palette,
            )
            .unwrap()
            .unwrap();
        assert!(effect.clear_marks);
        state
            .apply(
                &parse(json!({"action":"reset","tools":["rulers"]})).unwrap(),
                &palette,
            )
            .unwrap();
        assert!(state.rulers().is_empty());
        assert!(
            state.active().contains(&CanopyTool::Grid),
            "other layers untouched"
        );
        state
            .apply(&parse(json!({"action":"reset"})).unwrap(), &palette)
            .unwrap();
        assert!(state.is_idle());
    }

    #[test]
    fn s015_page_reading_requests_are_left_to_the_adapter() {
        let palette = palette();
        let mut state = CanopyState::default();
        for value in [
            json!({"action":"inspect","ref":"r1"}),
            json!({"action":"viewport"}),
            json!({"action":"xray"}),
            json!({"action":"find","text":"Hola"}),
            json!({"action":"laser","x":3,"y":4}),
        ] {
            assert!(
                state
                    .apply(&parse(value.clone()).unwrap(), &palette)
                    .unwrap()
                    .is_none(),
                "{value}"
            );
        }
    }

    #[test]
    fn s015_command_plan_step_and_lease_wiring() {
        let command: Command = serde_json::from_value(json!({
            "method":"canopy","params":{"space":"s","action":"highlight","ref":"r2","lease":"t"}
        }))
        .unwrap();
        command.validate().unwrap();
        assert!(command.requires_lease());
        assert_eq!(command.lease_token(), Some("t"));
        let read: Command = serde_json::from_value(json!({
            "method":"canopy","params":{"space":"s","action":"inspect","selector":"h1"}
        }))
        .unwrap();
        assert!(!read.requires_lease());
        let missing: Command =
            serde_json::from_value(json!({"method":"canopy","params":{"action":"status"}}))
                .unwrap();
        assert!(missing.validate().is_err(), "a command needs its space");
        // As a plan step it takes the plan's space and lease; `verb` never collides with `op`.
        let step: PlanStep = serde_json::from_value(json!({
            "op":"canopy","action":"draw","verb":"undo"
        }))
        .unwrap();
        step.validate().unwrap();
        assert_eq!(step.op_name(), "canopy");
        let Command::Canopy(query) = step.to_command("s9", Some("lease"), 1000).unwrap() else {
            panic!("canopy step");
        };
        assert_eq!(
            (query.space.as_str(), query.lease.as_deref()),
            ("s9", Some("lease"))
        );
        let with_space: PlanStep =
            serde_json::from_value(json!({"op":"canopy","action":"status","space":"x"})).unwrap();
        assert!(with_space.validate().is_err());
        let shot: Command = serde_json::from_value(json!({
            "method":"screenshot","params":{"space":"s","hideOverlays":true}
        }))
        .unwrap();
        assert!(matches!(
            shot,
            Command::Screenshot {
                hide_overlays: true,
                ..
            }
        ));
    }

    #[test]
    fn s015_evidence_replays_overlay_changes_but_not_reads() {
        let mut recorder = EvidenceRecorder::new(
            "e1".into(),
            "s".into(),
            EvidenceConfig::new(false, None, None, None),
            1_000,
            10,
        );
        let highlight = json!({"space":"s","action":"highlight","selector":"h1","label":"Paso 1","lease":"secret"});
        let read = json!({"space":"s","action":"inspect","selector":"h1"});
        recorder.record_command("canopy", &highlight, Ok(()), 3, Some(1), 11, 1_001);
        recorder.record_command("canopy", &read, Ok(()), 3, Some(1), 12, 1_002);
        assert!(evidence_command_has_effects("canopy", &highlight));
        assert!(!evidence_command_has_effects("canopy", &read));
        let plan = derive_reexecution_plan(recorder.entries());
        let steps = plan["plan"]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 1, "{plan}");
        assert_eq!(
            steps[0],
            json!({"op":"canopy","action":"highlight","selector":"h1","label":"Paso 1"})
        );
        assert!(serde_json::from_value::<PlanStep>(steps[0].clone()).is_ok());
    }

    #[test]
    fn s041_r1_style_targets_properties_states_and_pseudos() {
        let CanopyRequest::Style {
            elements,
            properties,
            pseudo,
            state,
            limit,
        } = parse(json!({"action":"style","selector":"input.mat-input","properties":["border-radius","border"],"pseudo":"::before","state":"hover"}))
            .unwrap()
        else {
            panic!("style")
        };
        assert_eq!(
            elements,
            CanopyElements::Query(FindQuery::Selector("input.mat-input".into()))
        );
        assert_eq!(properties.requested, vec!["border-radius", "border"]);
        assert_eq!(pseudo.as_deref(), Some("::before"));
        assert_eq!(state.as_deref(), Some("hover"));
        assert_eq!(limit, DEFAULT_CANOPY_STYLE_LIMIT);
        let CanopyRequest::Style {
            elements,
            properties,
            ..
        } = parse(json!({"action":"style","role":"button","name":"Guardar","limit":100})).unwrap()
        else {
            panic!("style by role")
        };
        assert_eq!(
            elements,
            CanopyElements::Query(FindQuery::Role {
                role: "button".into(),
                name: Some("Guardar".into())
            })
        );
        assert_eq!(
            properties.requested.len(),
            DEFAULT_CANOPY_STYLE_PROPERTIES.len()
        );
        assert!(matches!(
            parse(json!({"action":"style","ref":"r4","revision":2})).unwrap(),
            CanopyRequest::Style {
                elements: CanopyElements::Ref { .. },
                ..
            }
        ));
        assert!(matches!(
            parse(json!({"action":"style","text":"Total"})).unwrap(),
            CanopyRequest::Style {
                elements: CanopyElements::Query(FindQuery::Text(_)),
                ..
            }
        ));
        for (bad, why) in [
            (json!({"action":"style"}), "no target"),
            (json!({"action":"style","x":1,"y":2}), "points"),
            (
                json!({"action":"style","ref":"r1","selector":"a"}),
                "two targets",
            ),
            (
                json!({"action":"style","selector":"a","name":"x"}),
                "name without role",
            ),
            (
                json!({"action":"style","selector":"a","limit":101}),
                "limit",
            ),
            (
                json!({"action":"style","selector":"a","limit":0}),
                "limit 0",
            ),
            (
                json!({"action":"style","selector":"a","state":"hovered"}),
                "state",
            ),
            (
                json!({"action":"style","selector":"a","pseudo":"::foo"}),
                "pseudo",
            ),
            (
                json!({"action":"style","selector":"a","properties":["content"]}),
                "content",
            ),
            (
                json!({"action":"style","selector":"a","axis":"x"}),
                "align field",
            ),
        ] {
            let error = parse(bad).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{why}: {}", error.message);
        }
        let error = parse(json!({"action":"style","selector":"a","state":"hovered"})).unwrap_err();
        assert!(error.message.contains("focus-visible"), "{}", error.message);
        let error = parse(json!({"action":"style","selector":"a","pseudo":"before"})).unwrap_err();
        assert!(error.message.contains("::before"), "{}", error.message);
        let read: CanopyQuery = query(json!({"action":"style","selector":"a","state":"focus"}));
        assert!(
            !read.requires_lease(),
            "style is a read, also with a forced state"
        );
    }

    #[test]
    fn s041_r4_align_sets_axis_mode_and_tolerance() {
        let CanopyRequest::Align {
            from,
            to,
            axis,
            mode,
            tolerance,
            limit,
            ..
        } = parse(json!({
            "action":"align","from":{"selector":"th.name span"},"to":{"role":"cell"},"axis":"x"
        }))
        .unwrap()
        else {
            panic!("align")
        };
        assert_eq!(
            from,
            CanopyElements::Query(FindQuery::Selector("th.name span".into()))
        );
        assert_eq!(
            to,
            CanopyElements::Query(FindQuery::Role {
                role: "cell".into(),
                name: None
            })
        );
        assert_eq!(
            (axis, mode, tolerance),
            (AlignAxis::X, AlignMode::Center, None)
        );
        assert_eq!(limit, DEFAULT_CANOPY_FIND_LIMIT);
        let CanopyRequest::Align { from, mode, tolerance, .. } = parse(json!({
            "action":"align","from":{"ref":"r1"},"to":{"text":"Total"},"axis":"y","mode":"start","tolerance":0.5
        }))
        .unwrap()
        else {
            panic!("align by ref")
        };
        assert!(matches!(from, CanopyElements::Ref { .. }));
        assert_eq!((mode, tolerance), (AlignMode::Start, Some(0.5)));
        for (bad, why) in [
            (
                json!({"action":"align","from":{"ref":"r1"},"to":{"ref":"r2"}}),
                "axis required",
            ),
            (
                json!({"action":"align","from":{"ref":"r1"},"to":{"ref":"r2"},"axis":"z"}),
                "axis",
            ),
            (
                json!({"action":"align","from":{"ref":"r1"},"to":{"ref":"r2"},"axis":"x","mode":"middle"}),
                "mode",
            ),
            (
                json!({"action":"align","from":{"x":1,"y":1},"to":{"ref":"r2"},"axis":"x"}),
                "points",
            ),
            (
                json!({"action":"align","to":{"ref":"r2"},"axis":"x"}),
                "from required",
            ),
            (
                json!({"action":"align","from":{"ref":"r1"},"to":{"ref":"r2"},"axis":"x","tolerance":-1}),
                "tolerance",
            ),
            (
                json!({"action":"align","from":{"ref":"r1","text":"a"},"to":{"ref":"r2"},"axis":"x"}),
                "two targets",
            ),
            (
                json!({"action":"align","from":{"selector":"a","name":"x"},"to":{"ref":"r2"},"axis":"x"}),
                "name",
            ),
        ] {
            let error = parse(bad).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{why}: {}", error.message);
        }
        // `measure` keeps its point/element targets: no role/text there.
        let error = parse(json!({"action":"measure","from":{"role":"button"},"to":{"ref":"r2"}}))
            .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(
            !query(json!({"action":"align","from":{"ref":"r1"},"to":{"ref":"r2"},"axis":"x"}))
                .requires_lease()
        );
    }

    #[test]
    fn s030_r5_canopy_find_matches_through_the_core_locator() {
        // Canopy keeps its case-insensitive substring rule, expressed as a core `find`
        // locator with `exact:false`; an empty name means "any name" (and then `exact`
        // does not apply).
        assert_eq!(
            FindQuery::Role {
                role: "button".into(),
                name: Some("Dos".into())
            }
            .core_locator(),
            Locator {
                role: Some("button".into()),
                name: Some("Dos".into()),
                exact: Some(false),
                ..Default::default()
            }
        );
        for empty in [None, Some(String::new()), Some("  ".into())] {
            assert_eq!(
                FindQuery::Role {
                    role: "link".into(),
                    name: empty
                }
                .core_locator(),
                Locator {
                    role: Some("link".into()),
                    ..Default::default()
                }
            );
        }
        assert_eq!(
            FindQuery::Text("dentro".into()).core_locator(),
            Locator {
                text: Some("dentro".into()),
                exact: Some(false),
                ..Default::default()
            }
        );
        assert_eq!(
            FindQuery::Selector("#b".into()).core_locator(),
            Locator {
                selector: Some("#b".into()),
                ..Default::default()
            }
        );
        // Every mapped locator is a valid core `find` locator.
        for query in [
            FindQuery::Role {
                role: "button".into(),
                name: None,
            },
            FindQuery::Text("x".into()),
            FindQuery::Selector("a".into()),
        ] {
            assert!(query.core_locator().strategy().is_ok());
        }
    }
}
