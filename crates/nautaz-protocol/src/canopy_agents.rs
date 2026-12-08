//! Spec 049: Canopy for agents — the pure logic behind `canopy diagnose` (why an element
//! is clipped, covered, truncated…), `spacing` (gaps between siblings), `cascade` (which
//! declaration set a value), the before/after check and `reference` (pixel differences
//! against a mockup, by region).
//!
//! The page runtime only measures facts; everything that decides (thresholds, verdicts,
//! hints, the cascade winner) lives here and is unit-tested.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_DIAGNOSE_LIMIT: u32 = 5;
pub const MAX_DIAGNOSE_LIMIT: u32 = 20;
/// WCAG 2.2 SC 2.5.8 Target Size (Minimum).
pub const MIN_TARGET_PX: f64 = 24.0;
pub const DEFAULT_SPACING_TOLERANCE: f64 = 0.5;
pub const MAX_SPACING_TOLERANCE: f64 = 64.0;
pub const DEFAULT_SPACING_ITEMS: u32 = 24;
pub const MAX_SPACING_ITEMS: u32 = 60;
pub const MAX_CASCADE_PROPERTIES: usize = 12;
pub const MAX_ANNOTATE_ITEMS: usize = 20;
pub const MAX_NOTE_CHARS: usize = 300;
/// Saved before/after records kept per space (the oldest goes first).
pub const MAX_SAVED_CHECKS: usize = 8;
pub const MAX_CHECK_NAME_CHARS: usize = 40;
pub const DEFAULT_REFERENCE_REGIONS: u32 = 8;
pub const MAX_REFERENCE_REGIONS: u32 = 24;
pub const DEFAULT_REFERENCE_THRESHOLD: f64 = 0.1;
/// Side of the cells differing pixels are grouped by (image pixels).
pub const REFERENCE_CELL_PX: u32 = 16;
const CASCADE_VALUE_CHARS: usize = 200;
const CASCADE_OVERRIDDEN: usize = 4;
const CASCADE_VARIABLES: usize = 6;
/// A cut below this is layout rounding, not a defect.
const MIN_CUT_PX: f64 = 1.0;

fn r2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn rect_json(rect: CanopyRect) -> Value {
    json!({"x": r2(rect.x), "y": r2(rect.y), "width": r2(rect.width), "height": r2(rect.height)})
}

// ---------- diagnose ----------

/// One stacking context on the way from the root to an element; the last entry of a
/// chain is the element itself (a context or not).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StackEntry {
    /// Identity of the element inside one probe (selectors may repeat).
    pub key: u32,
    pub selector: String,
    /// `None` is `z-index:auto`.
    pub z_index: Option<i64>,
    /// Why it is a stacking context (`root`, `z-index`, `transform`, `opacity`…).
    pub reason: String,
    pub positioned: bool,
}

/// An ancestor whose overflow cuts part of the element (px per side).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClipFact {
    pub by: String,
    pub overflow: String,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HiddenFact {
    pub reason: String,
    /// The ancestor that hides it; `None` when it is the element itself.
    pub by: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TextFact {
    pub ellipsis: bool,
    pub line_clamp: bool,
}

/// Another element painted over the sampled points of the element.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CoverFact {
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub selector: String,
    /// Sampled points it covers.
    pub points: u32,
    /// It covers the center (where a click lands).
    pub center: bool,
    pub later_in_dom: bool,
    pub chain: Vec<StackEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ParentFact {
    pub selector: String,
    pub display: String,
    pub direction: String,
    pub wrap: String,
    /// `[row-gap, column-gap]` in px.
    pub gap: [f64; 2],
    pub align_items: String,
    pub justify_content: String,
    pub columns: String,
    pub overflow: String,
    /// Border box, document coordinates.
    pub rect: CanopyRect,
}

/// What the page runtime measured about one element.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiagnoseFacts {
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub selector: String,
    pub tag: String,
    pub role: String,
    pub name: String,
    pub interactive: bool,
    /// An inline target inside a line of text (exempt from the target size).
    pub inline: bool,
    pub has_text: bool,
    /// Border box, document coordinates.
    pub rect: CanopyRect,
    /// `[top, right, bottom, left]` px.
    pub margin: [f64; 4],
    pub border: [f64; 4],
    pub padding: [f64; 4],
    /// `[width, height]` of the content box.
    pub content: [f64; 2],
    pub display: String,
    pub position: String,
    pub overflow_x: String,
    pub overflow_y: String,
    /// `[clientWidth, clientHeight]` and `[scrollWidth, scrollHeight]`.
    pub client: [f64; 2],
    pub scroll: [f64; 2],
    pub hidden: Option<HiddenFact>,
    /// Nearest clipping ancestor first.
    pub clips: Vec<ClipFact>,
    pub text: Option<TextFact>,
    /// Points sampled for the hit test.
    pub sampled: u32,
    pub covers: Vec<CoverFact>,
    /// Stacking contexts from the root down to the element.
    pub chain: Vec<StackEntry>,
    pub doc_width: f64,
    pub parent: Option<ParentFact>,
    pub flex: String,
    pub align_self: String,
    pub min_width: String,
}

fn z_text(z_index: Option<i64>) -> String {
    z_index.map_or_else(|| "auto".to_string(), |z| z.to_string())
}

/// Why `cover` paints above `target`: the first stacking contexts where their chains part
/// decide, never the z-index of the element itself when it sits in a lower context.
pub fn stacking_verdict(target: &[StackEntry], cover: &[StackEntry], later_in_dom: bool) -> String {
    let split = target
        .iter()
        .zip(cover)
        .position(|(a, b)| a.key != b.key)
        .unwrap_or(usize::MAX);
    let (Some(a), Some(b)) = (target.get(split), cover.get(split)) else {
        return "it is painted later in the same stacking context".to_string();
    };
    let own = split + 1 == target.len();
    let (za, zb) = (a.z_index.unwrap_or(0), b.z_index.unwrap_or(0));
    if zb > za {
        if own {
            return format!(
                "`{}` has z-index {} and paints above this element (z-index {}) in the same stacking context",
                b.selector,
                z_text(b.z_index),
                z_text(a.z_index)
            );
        }
        let mine = target.last().map(|e| z_text(e.z_index)).unwrap_or_default();
        let reason = if a.reason.is_empty() {
            String::new()
        } else {
            format!("created by {}, ", a.reason)
        };
        return format!(
            "this element is inside the stacking context `{}` ({reason}z-index {}), which paints below `{}` (z-index {}); its own z-index {mine} cannot escape it",
            a.selector,
            z_text(a.z_index),
            b.selector,
            z_text(b.z_index)
        );
    }
    if zb == za {
        if b.positioned && !a.positioned {
            return format!(
                "`{}` is positioned and paints above non-positioned content at the same level",
                b.selector
            );
        }
        if later_in_dom {
            return format!(
                "same stacking level: `{}` comes later in the DOM and paints on top",
                b.selector
            );
        }
        return format!("same stacking level: `{}` paints on top", b.selector);
    }
    format!(
        "`{}` paints on top although its z-index ({}) is lower: z-index does not explain it (check floats, negative margins or transforms)",
        b.selector,
        z_text(b.z_index)
    )
}

fn sides_json(values: [(&str, f64); 4]) -> Value {
    let map: Map<String, Value> = values
        .into_iter()
        .filter(|(_, value)| *value >= MIN_CUT_PX)
        .map(|(name, value)| (name.to_string(), json!(r2(value))))
        .collect();
    Value::Object(map)
}

fn clipping(overflow: &str) -> bool {
    matches!(overflow, "hidden" | "clip")
}

fn diagnose_issues(facts: &DiagnoseFacts) -> Vec<Value> {
    let mut issues = Vec::new();
    if let Some(hidden) = &facts.hidden {
        let mut issue = json!({
            "code": "hidden", "severity": "error", "reason": hidden.reason,
            "hint": "nothing is painted: change the property named in `reason` on the element in `by` (or on this element when `by` is absent)",
        });
        if let Some(by) = &hidden.by {
            issue["by"] = json!(by);
        }
        return vec![issue];
    }
    let (width, height) = (facts.rect.width, facts.rect.height);
    if width <= 0.0 || height <= 0.0 {
        return vec![json!({
            "code": "zeroSize", "severity": "error", "size": [r2(width), r2(height)],
            "hint": "the box has no area: check width/height, an empty flex/grid item, or content that is absolutely positioned out of it",
        })];
    }
    for clip in &facts.clips {
        if !clipping(&clip.overflow) {
            continue;
        }
        let cut = sides_json([
            ("top", clip.top),
            ("right", clip.right),
            ("bottom", clip.bottom),
            ("left", clip.left),
        ]);
        if cut.as_object().is_some_and(Map::is_empty) {
            continue;
        }
        issues.push(json!({
            "code": "clipped", "severity": "error", "by": clip.by, "overflow": clip.overflow, "cut": cut,
            "hint": format!(
                "`{}` has overflow:{} and cuts this element: give it room (size, wrapping, min-width:0 on a flex item) or change the overflow of `{}`",
                clip.by, clip.overflow, clip.by
            ),
        }));
    }
    let sampled = facts.sampled.max(1) as f64;
    for cover in &facts.covers {
        let coverage = r2(cover.points as f64 / sampled);
        if !cover.center && coverage < 0.4 {
            continue;
        }
        let mut issue = json!({
            "code": "overlapped", "severity": "error", "by": cover.selector, "coverage": coverage,
            "why": stacking_verdict(&facts.chain, &cover.chain, cover.later_in_dom),
            "hint": "move one of them, or raise this element in the stacking context named in `why` (z-index only works on positioned, flex or grid items)",
        });
        if let Some(reference) = &cover.reference {
            issue["byRef"] = json!(reference);
        }
        issues.push(issue);
    }
    let over_x = facts.scroll[0] - facts.client[0];
    let over_y = facts.scroll[1] - facts.client[1];
    let cut_x = facts.client[0] > 0.0 && over_x > MIN_CUT_PX && clipping(&facts.overflow_x);
    let cut_y = facts.client[1] > 0.0 && over_y > MIN_CUT_PX && clipping(&facts.overflow_y);
    if cut_x || cut_y {
        let mut hidden = Map::new();
        if cut_x {
            hidden.insert("x".into(), json!(r2(over_x)));
        }
        if cut_y {
            hidden.insert("y".into(), json!(r2(over_y)));
        }
        if facts.has_text {
            let text = facts.text.clone().unwrap_or_default();
            let how = if cut_x && text.ellipsis {
                "ellipsis"
            } else if cut_y && text.line_clamp {
                "line-clamp"
            } else {
                "clipped"
            };
            issues.push(json!({
                "code": "truncated", "severity": "warning", "how": how, "hiddenPx": hidden,
                "hint": "part of the text is not shown: widen the box, allow wrapping, shorten the text, or keep the truncation and expose the full text (title/tooltip)",
            }));
        } else {
            issues.push(json!({
                "code": "clipsContent", "severity": "warning", "hiddenPx": hidden,
                "hint": "its own overflow hides part of its content: enlarge the box or let the content shrink/wrap",
            }));
        }
    }
    let spill_x = facts.client[0] > 0.0 && over_x > MIN_CUT_PX && facts.overflow_x == "visible";
    let spill_y = facts.client[1] > 0.0 && over_y > MIN_CUT_PX && facts.overflow_y == "visible";
    if spill_x || spill_y {
        let mut by = Map::new();
        if spill_x {
            by.insert("x".into(), json!(r2(over_x)));
        }
        if spill_y {
            by.insert("y".into(), json!(r2(over_y)));
        }
        issues.push(json!({
            "code": "spills", "severity": "warning", "by": by,
            "hint": "the content is larger than the box and paints outside it (overflow:visible): let the box grow, wrap the content or set an overflow",
        }));
    }
    let out_of_flow = matches!(facts.position.as_str(), "absolute" | "fixed");
    if let Some(parent) = &facts.parent
        && !out_of_flow
        && parent.overflow == "visible"
    {
        let r = facts.rect;
        let p = parent.rect;
        let beyond = sides_json([
            ("top", p.y - r.y),
            ("right", r.x + r.width - (p.x + p.width)),
            ("bottom", r.y + r.height - (p.y + p.height)),
            ("left", p.x - r.x),
        ]);
        if beyond.as_object().is_some_and(|map| !map.is_empty()) {
            let hint = if parent.display.contains("flex") || parent.display.contains("grid") {
                "flex and grid items do not shrink below their content: set min-width:0 (or min-height:0) on this item, or let its content wrap"
            } else {
                "wider or taller than its parent: check a fixed width, width:100% plus padding without box-sizing:border-box, or negative margins"
            };
            issues.push(json!({
                "code": "overflowsParent", "severity": "warning", "by": parent.selector,
                "beyond": beyond, "hint": hint,
            }));
        }
    }
    if facts.doc_width > 0.0 && facts.position != "fixed" {
        let r = facts.rect;
        let beyond = sides_json([
            ("top", 0.0),
            ("right", r.x + r.width - facts.doc_width),
            ("bottom", 0.0),
            ("left", -r.x),
        ]);
        if beyond.as_object().is_some_and(|map| !map.is_empty()) {
            issues.push(json!({
                "code": "outsideDocument", "severity": "error", "beyond": beyond,
                "hint": "it extends past the page width: the page scrolls sideways or the part beyond the left edge is unreachable",
            }));
        }
    }
    if facts.interactive && !facts.inline && (width < MIN_TARGET_PX || height < MIN_TARGET_PX) {
        issues.push(json!({
            "code": "smallTarget", "severity": "warning", "size": [r2(width), r2(height)],
            "min": MIN_TARGET_PX,
            "hint": "WCAG 2.2 SC 2.5.8: make the target at least 24×24 CSS px (padding counts) or keep 24 px between target centres",
        }));
    }
    issues
}

fn put(map: &mut Map<String, Value>, key: &str, value: &str) {
    if !value.is_empty() {
        map.insert(key.to_string(), json!(value));
    }
}

/// The compact record of one element: geometry, box, layout context, stacking and the
/// issues found. Empty facts are omitted.
pub fn diagnose_element(facts: &DiagnoseFacts) -> Value {
    let mut out = Map::new();
    if let Some(reference) = &facts.reference {
        out.insert("ref".into(), json!(reference));
    }
    out.insert("selector".into(), json!(facts.selector));
    out.insert("tag".into(), json!(facts.tag));
    put(&mut out, "role", &facts.role);
    put(&mut out, "name", &facts.name);
    out.insert("rect".into(), rect_json(facts.rect));
    let quad = |values: [f64; 4]| json!(values.map(r2));
    out.insert(
        "box".into(),
        json!({
            "margin": quad(facts.margin), "border": quad(facts.border),
            "padding": quad(facts.padding), "content": facts.content.map(r2),
        }),
    );
    let mut layout = Map::new();
    layout.insert("display".into(), json!(facts.display));
    layout.insert("position".into(), json!(facts.position));
    put(&mut layout, "flex", &facts.flex);
    put(&mut layout, "alignSelf", &facts.align_self);
    put(&mut layout, "minWidth", &facts.min_width);
    if let Some(parent) = &facts.parent {
        let mut entry = Map::new();
        entry.insert("selector".into(), json!(parent.selector));
        entry.insert("display".into(), json!(parent.display));
        put(&mut entry, "direction", &parent.direction);
        put(&mut entry, "wrap", &parent.wrap);
        if parent.gap != [0.0, 0.0] {
            entry.insert("gap".into(), json!(parent.gap.map(r2)));
        }
        put(&mut entry, "alignItems", &parent.align_items);
        put(&mut entry, "justifyContent", &parent.justify_content);
        put(&mut entry, "columns", &parent.columns);
        if parent.overflow != "visible" {
            put(&mut entry, "overflow", &parent.overflow);
        }
        layout.insert("parent".into(), Value::Object(entry));
    }
    out.insert("layout".into(), Value::Object(layout));
    if let Some(own) = facts.chain.last() {
        let context = facts.chain.iter().rev().nth(1);
        let mut stacking = Map::new();
        stacking.insert("zIndex".into(), json!(own.z_index));
        if !own.reason.is_empty() {
            stacking.insert("creates".into(), json!(own.reason));
        }
        if let Some(context) = context {
            stacking.insert("context".into(), json!(context.selector));
        }
        out.insert("stacking".into(), Value::Object(stacking));
    }
    out.insert("issues".into(), Value::Array(diagnose_issues(facts)));
    Value::Object(out)
}

/// `diagnose` result: every element and the issue counts by code.
pub fn diagnose_report(facts: &[DiagnoseFacts], total: usize, truncated: bool) -> Value {
    let elements: Vec<Value> = facts.iter().map(diagnose_element).collect();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut with_issues = 0u64;
    for element in &elements {
        let issues = element["issues"].as_array().map_or(&[][..], Vec::as_slice);
        if !issues.is_empty() {
            with_issues += 1;
        }
        for issue in issues {
            *counts
                .entry(issue["code"].as_str().unwrap_or_default().to_string())
                .or_default() += 1;
        }
    }
    json!({
        "summary": {"elements": elements.len(), "withIssues": with_issues, "issues": counts},
        "elements": elements,
        "total": total,
        "truncated": truncated,
        "coordinates": "document",
    })
}

// ---------- before / after ----------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CheckItem {
    pub rect: Option<CanopyRect>,
    pub issues: BTreeSet<String>,
}

/// What a `diagnose`/`spacing` read found, keyed by selector, to compare after a fix.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CheckRecord {
    pub items: BTreeMap<String, CheckItem>,
}

fn rect_of(value: &Value) -> Option<CanopyRect> {
    serde_json::from_value(value.clone()).ok()
}

pub fn diagnose_check(report: &Value) -> CheckRecord {
    let mut record = CheckRecord::default();
    for element in report["elements"].as_array().into_iter().flatten() {
        let key = element["selector"].as_str().unwrap_or_default().to_string();
        let item = record.items.entry(key).or_default();
        item.rect = rect_of(&element["rect"]);
        for issue in element["issues"].as_array().into_iter().flatten() {
            if let Some(code) = issue["code"].as_str() {
                item.issues.insert(code.to_string());
            }
        }
    }
    record
}

pub fn spacing_check(report: &Value) -> CheckRecord {
    let mut record = CheckRecord::default();
    let items = report["items"].as_array().cloned().unwrap_or_default();
    let selector = |index: &Value| -> String {
        let position = index.as_u64().unwrap_or(0) as usize;
        items
            .get(position.wrapping_sub(1))
            .and_then(|item| item["selector"].as_str())
            .unwrap_or_default()
            .to_string()
    };
    for item in &items {
        let key = item["selector"].as_str().unwrap_or_default().to_string();
        record.items.entry(key).or_default().rect = rect_of(&item["rect"]);
    }
    for gap in report["gaps"].as_array().into_iter().flatten() {
        let key = format!(
            "{} | {}",
            selector(&gap["between"][0]),
            selector(&gap["between"][1])
        );
        let item = record.items.entry(key).or_default();
        if gap["outlier"] == json!(true) {
            item.issues.insert("gap".to_string());
        }
    }
    for outlier in report["alignment"]["outliers"]
        .as_array()
        .into_iter()
        .flatten()
    {
        record
            .items
            .entry(selector(&outlier["index"]))
            .or_default()
            .issues
            .insert("misaligned".to_string());
    }
    record
}

/// What changed between two records: `fixed`, `new` and `remaining` issues, boxes that
/// `moved`, and a verdict (`fixed`, `improved`, `unchanged`, `regressed`, `clean`).
pub fn check_changes(before: &CheckRecord, after: &CheckRecord) -> Value {
    let pair = |key: &str, code: &str| json!({"key": key, "code": code});
    let (mut fixed, mut new, mut remaining) = (Vec::new(), Vec::new(), Vec::new());
    let (mut moved, mut missing, mut added) = (Vec::new(), Vec::new(), Vec::new());
    let mut unresolved_missing = false;
    for (key, old) in &before.items {
        let Some(now) = after.items.get(key) else {
            missing.push(json!(key));
            unresolved_missing |= !old.issues.is_empty();
            continue;
        };
        for code in &old.issues {
            if now.issues.contains(code) {
                remaining.push(pair(key, code));
            } else {
                fixed.push(pair(key, code));
            }
        }
        for code in now.issues.difference(&old.issues) {
            new.push(pair(key, code));
        }
        if let (Some(a), Some(b)) = (old.rect, now.rect) {
            let delta = [b.x - a.x, b.y - a.y, b.width - a.width, b.height - a.height];
            if delta.iter().any(|value| value.abs() >= 0.5) {
                moved.push(json!({
                    "key": key, "dx": r2(delta[0]), "dy": r2(delta[1]),
                    "dw": r2(delta[2]), "dh": r2(delta[3]),
                }));
            }
        }
    }
    for (key, now) in &after.items {
        if !before.items.contains_key(key) {
            added.push(json!(key));
            for code in &now.issues {
                new.push(pair(key, code));
            }
        }
    }
    let verdict = if !new.is_empty() {
        "regressed"
    } else if remaining.is_empty() && !unresolved_missing {
        if fixed.is_empty() { "clean" } else { "fixed" }
    } else if fixed.is_empty() {
        "unchanged"
    } else {
        "improved"
    };
    json!({
        "verdict": verdict, "fixed": fixed, "new": new, "remaining": remaining,
        "moved": moved, "missing": missing, "added": added,
    })
}

/// A name for `save`/`against`: letters, digits, `-`, `_` and `.`.
pub fn validate_check_name(name: &str) -> Result<String, CommandError> {
    let name = name.trim();
    let valid = !name.is_empty()
        && name.chars().count() <= MAX_CHECK_NAME_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !valid {
        return Err(CommandError::invalid_argument(format!(
            "save/against take a name of 1..={MAX_CHECK_NAME_CHARS} letters, digits, `-`, `_` or `.`"
        )));
    }
    Ok(name.to_string())
}

/// The saved records of one space, newest last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedChecks {
    entries: Vec<(String, CheckRecord)>,
}
impl SavedChecks {
    pub fn save(&mut self, name: &str, record: CheckRecord) {
        self.entries.retain(|(existing, _)| existing != name);
        self.entries.push((name.to_string(), record));
        if self.entries.len() > MAX_SAVED_CHECKS {
            self.entries.remove(0);
        }
    }
    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|(name, _)| name.as_str()).collect()
    }
    pub fn get(&self, name: &str) -> Result<&CheckRecord, CommandError> {
        self.entries
            .iter()
            .find(|(existing, _)| existing == name)
            .map(|(_, record)| record)
            .ok_or_else(|| {
                let names = self.names();
                CommandError::new(
                    "CANOPY_NOT_FOUND",
                    if names.is_empty() {
                        format!("no saved check {name:?}: run the read with save:{name:?} first")
                    } else {
                        format!("no saved check {name:?}; saved: {}", names.join(", "))
                    },
                )
            })
    }
}

// ---------- spacing ----------

#[derive(Debug, Clone, PartialEq)]
pub struct SpacingItem {
    pub reference: Option<String>,
    pub selector: String,
    /// Border box, document coordinates.
    pub rect: CanopyRect,
}

/// The text of a chip: one decimal is all a drawn label needs (`3.99` reads as `4`); the
/// report keeps two.
fn px_text(value: f64) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

/// The largest group of values that lie within `tolerance` of the group's smallest one:
/// `(representative, tie)`.
fn modal(values: &[f64], tolerance: f64) -> Option<(f64, bool)> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut groups: Vec<(f64, usize)> = Vec::new();
    for value in sorted {
        match groups.last_mut() {
            Some((first, count)) if value - *first <= tolerance => *count += 1,
            _ => groups.push((value, 1)),
        }
    }
    let best = groups.iter().map(|(_, count)| *count).max()?;
    let mut winners = groups.iter().filter(|(_, count)| *count == best);
    let first = winners.next()?.0;
    Some((first, winners.next().is_some()))
}

/// Spec 049 R02: gaps between consecutive items along `axis` (auto-detected when `None`),
/// the usual gap and the ones that differ, cross-axis alignment, insets against the
/// container, and the labelled segments to draw.
pub fn spacing_report(
    items: &[SpacingItem],
    axis: Option<AlignAxis>,
    tolerance: f64,
    container: Option<CanopyRect>,
) -> Value {
    let tolerance = tolerance.max(0.0);
    let main = |r: CanopyRect, axis: AlignAxis| match axis {
        AlignAxis::X => (r.x, r.x + r.width),
        AlignAxis::Y => (r.y, r.y + r.height),
    };
    let axis = axis.unwrap_or_else(|| {
        let (mut across, mut down) = (0, 0);
        for pair in items.windows(2) {
            let (a, b) = (pair[0].rect, pair[1].rect);
            if b.x >= a.x + a.width - tolerance {
                across += 1;
            }
            if b.y >= a.y + a.height - tolerance {
                down += 1;
            }
        }
        if across > down {
            AlignAxis::X
        } else {
            AlignAxis::Y
        }
    });
    let cross_axis = match axis {
        AlignAxis::X => AlignAxis::Y,
        AlignAxis::Y => AlignAxis::X,
    };
    // Lines: a new one starts when an item goes back along the main axis (wrap).
    let mut lines: Vec<Vec<usize>> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let wraps = lines
            .last()
            .and_then(|line| line.last())
            .is_none_or(|&previous| {
                main(item.rect, axis).0 < main(items[previous].rect, axis).0 - tolerance
            });
        if wraps {
            lines.push(vec![index]);
        } else if let Some(line) = lines.last_mut() {
            line.push(index);
        }
    }
    // Gaps inside each line.
    let mut gaps: Vec<(usize, usize, f64)> = Vec::new();
    for line in &lines {
        for pair in line.windows(2) {
            let px = main(items[pair[1]].rect, axis).0 - main(items[pair[0]].rect, axis).1;
            gaps.push((pair[0], pair[1], r2(px)));
        }
    }
    let values: Vec<f64> = gaps.iter().map(|gap| gap.2).collect();
    let mode = modal(&values, tolerance);
    let mut issues = Vec::new();
    let mut segments = Vec::new();
    let mut gap_list = Vec::new();
    for (a, b, px) in &gaps {
        let outlier = mode.is_some_and(|(mode, _)| (px - mode).abs() > tolerance);
        let mut entry = json!({"between": [a + 1, b + 1], "px": px});
        if let (true, Some((mode, _))) = (outlier, mode) {
            entry["outlier"] = json!(true);
            entry["delta"] = json!(r2(px - mode));
            issues.push(json!({
                "code": "gap", "between": [a + 1, b + 1], "px": px, "expected": mode,
                "delta": r2(px - mode),
                "hint": "this gap differs from the usual one: check a margin on one of the two items or a missing/extra wrapper",
            }));
        }
        gap_list.push(entry);
        let (ra, rb) = (items[*a].rect, items[*b].rect);
        let (a_cross, b_cross) = (main(ra, cross_axis), main(rb, cross_axis));
        let (low, high) = (a_cross.0.max(b_cross.0), a_cross.1.min(b_cross.1));
        let cross = if high > low {
            (low + high) / 2.0
        } else {
            (a_cross.0 + a_cross.1 + b_cross.0 + b_cross.1) / 4.0
        };
        let (from, to) = (main(ra, axis).1, main(rb, axis).0);
        let (x1, y1, x2, y2) = match axis {
            AlignAxis::X => (from, cross, to, cross),
            AlignAxis::Y => (cross, from, cross, to),
        };
        segments.push(json!({
            "x1": r2(x1), "y1": r2(y1), "x2": r2(x2), "y2": r2(y2),
            "label": px_text(*px), "outlier": outlier,
        }));
    }
    let gap = mode.map_or(Value::Null, |(mode, tie)| {
        let mut summary = json!({
            "mode": mode,
            "min": values.iter().copied().fold(f64::INFINITY, f64::min),
            "max": values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            "consistent": !gap_list.iter().any(|gap| gap["outlier"] == json!(true)),
        });
        if tie {
            summary["modeTie"] = json!(true);
        }
        summary
    });
    // Cross-axis alignment: the edge most items share, line by line.
    let edge_names = match axis {
        AlignAxis::Y => ["left", "center", "right"],
        AlignAxis::X => ["top", "center", "bottom"],
    };
    let coordinate = |index: usize, edge: usize| {
        let (start, end) = main(items[index].rect, cross_axis);
        match edge {
            0 => start,
            1 => (start + end) / 2.0,
            _ => end,
        }
    };
    // In a column the start edge is the line the eye follows: when most items share it, an
    // item off that line is the defect even if another edge happens to agree (a block item
    // indented by a margin is narrower, so every right edge still matches).
    let mut best: Option<(usize, usize, Vec<Value>)> = None;
    let mut leading: Option<(usize, usize, Vec<Value>)> = None;
    for edge in 0..3 {
        let mut agreement = 0usize;
        let mut outliers = Vec::new();
        for line in &lines {
            let coordinates: Vec<f64> = line.iter().map(|&index| coordinate(index, edge)).collect();
            let Some((usual, _)) = modal(&coordinates, tolerance) else {
                continue;
            };
            for (&index, value) in line.iter().zip(&coordinates) {
                if (value - usual).abs() <= tolerance {
                    agreement += 1;
                } else {
                    outliers.push(json!({"index": index + 1, "delta": r2(value - usual)}));
                }
            }
        }
        if edge == 0 && axis == AlignAxis::Y && agreement * 2 > items.len() {
            leading = Some((edge, agreement, outliers.clone()));
        }
        if best.as_ref().is_none_or(|(_, top, _)| agreement > *top) {
            best = Some((edge, agreement, outliers));
        }
    }
    let best = leading.or(best);
    let alignment = best.map_or(Value::Null, |(edge, _, outliers)| {
        for outlier in &outliers {
            issues.push(json!({
                "code": "misaligned", "index": outlier["index"], "edge": edge_names[edge],
                "delta": outlier["delta"],
                "hint": "its edge is off the line the other items share: check a margin, padding or a different width/alignment on this item",
            }));
        }
        json!({"edge": edge_names[edge], "consistent": outliers.is_empty(), "outliers": outliers})
    });
    let mut report = json!({
        "axis": axis.as_str(),
        "count": items.len(),
        "lines": lines.len(),
        "items": items.iter().enumerate().map(|(index, item)| {
            let mut entry = json!({"index": index + 1, "selector": item.selector, "rect": rect_json(item.rect)});
            if let Some(reference) = &item.reference {
                entry["ref"] = json!(reference);
            }
            entry
        }).collect::<Vec<_>>(),
        "gaps": gap_list,
        "gap": gap,
        "alignment": alignment,
        "issues": issues,
        "segments": segments,
        "tolerance": tolerance,
        "coordinates": "document",
    });
    if lines.len() > 1 {
        let extent = |line: &Vec<usize>| {
            line.iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |acc, &index| {
                    let (start, end) = main(items[index].rect, cross_axis);
                    (acc.0.min(start), acc.1.max(end))
                })
        };
        report["lineGaps"] = json!(
            lines
                .windows(2)
                .map(|pair| r2(extent(&pair[1]).0 - extent(&pair[0]).1))
                .collect::<Vec<_>>()
        );
    }
    if let (Some(container), false) = (container, items.is_empty()) {
        let (mut left, mut top) = (f64::INFINITY, f64::INFINITY);
        let (mut right, mut bottom) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for item in items {
            left = left.min(item.rect.x);
            top = top.min(item.rect.y);
            right = right.max(item.rect.x + item.rect.width);
            bottom = bottom.max(item.rect.y + item.rect.height);
        }
        report["insets"] = json!({
            "top": r2(top - container.y),
            "right": r2(container.x + container.width - right),
            "bottom": r2(container.y + container.height - bottom),
            "left": r2(left - container.x),
        });
    }
    report
}

// ---------- cascade ----------

/// A stylesheet DevTools announced (`CSS.styleSheetAdded`), by `styleSheetId`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CascadeSheet {
    pub url: Option<String>,
    /// A `<style>` element of the document (`start_line` is its line in the HTML).
    pub inline: bool,
    pub start_line: u32,
}

pub struct CascadeInput<'a> {
    /// The result of DevTools `CSS.getMatchedStylesForNode`.
    pub matched: &'a Value,
    /// Computed longhands of the element.
    pub computed: &'a Map<String, Value>,
    pub sheets: &'a BTreeMap<String, CascadeSheet>,
    pub element: &'a str,
    /// Selectors of the ancestors, nearest first (the order of `inherited`).
    pub ancestors: &'a [String],
}

/// One requested property: itself, or the longhands of a shorthand.
#[derive(Debug, Clone, PartialEq)]
pub struct CascadeProperty {
    pub name: String,
    pub longhands: Vec<String>,
}

/// Properties `style` leaves out because they carry URLs; `cascade` reads them with the
/// URLs redacted.
const CASCADE_URL_PROPERTIES: [&str; 4] = [
    "background-image",
    "mask-image",
    "list-style-image",
    "border-image-source",
];

/// Validate `properties` of `cascade`: the `style` allowlist, the URL-carrying image
/// properties (redacted) and custom properties (`--token`).
pub fn cascade_properties(requested: &[String]) -> Result<Vec<CascadeProperty>, CommandError> {
    if requested.is_empty() {
        return Err(CommandError::invalid_argument(
            "cascade requires properties (e.g. [\"color\",\"padding\",\"--brand\"])",
        ));
    }
    if requested.len() > MAX_CASCADE_PROPERTIES {
        return Err(CommandError::invalid_argument(format!(
            "cascade takes at most {MAX_CASCADE_PROPERTIES} properties"
        )));
    }
    let mut out: Vec<CascadeProperty> = Vec::new();
    for raw in requested {
        let trimmed = raw.trim();
        let property = if let Some(custom) = trimmed.strip_prefix("--") {
            let valid = !custom.is_empty()
                && trimmed.len() <= 64
                && custom
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
            if !valid {
                return Err(CommandError::invalid_argument(format!(
                    "invalid custom property name {trimmed:?}"
                )));
            }
            CascadeProperty {
                name: trimmed.to_string(),
                longhands: vec![trimmed.to_string()],
            }
        } else {
            let name = trimmed.to_ascii_lowercase();
            if let Some(longhands) = style_shorthand(&name) {
                CascadeProperty { name, longhands }
            } else if style_longhand_allowed(&name)
                || CASCADE_URL_PROPERTIES.contains(&name.as_str())
            {
                CascadeProperty {
                    longhands: vec![name.clone()],
                    name,
                }
            } else {
                return Err(CommandError::invalid_argument(format!(
                    "cascade does not read `{name}`; allowed: the properties of canopy style \
                     (capabilities.canopy.style), {} and custom properties (--name)",
                    CASCADE_URL_PROPERTIES.join(", ")
                )));
            }
        };
        if !out.iter().any(|existing| existing.name == property.name) {
            out.push(property);
        }
    }
    Ok(out)
}

const INHERITED_PROPERTIES: [&str; 40] = [
    "color",
    "cursor",
    "direction",
    "font-family",
    "font-feature-settings",
    "font-kerning",
    "font-size",
    "font-stretch",
    "font-style",
    "font-variant",
    "font-variant-caps",
    "font-variant-numeric",
    "font-variation-settings",
    "font-weight",
    "hyphens",
    "letter-spacing",
    "line-height",
    "list-style-image",
    "list-style-position",
    "list-style-type",
    "overflow-wrap",
    "pointer-events",
    "quotes",
    "tab-size",
    "text-align",
    "text-indent",
    "text-rendering",
    "text-shadow",
    "text-transform",
    "text-wrap",
    "visibility",
    "white-space",
    "word-break",
    "word-spacing",
    "writing-mode",
    "border-collapse",
    "border-spacing",
    "caption-side",
    "fill",
    "stroke",
];

fn inherits(name: &str) -> bool {
    name.starts_with("--") || INHERITED_PROPERTIES.contains(&name)
}

/// A value as reported: `!important` stripped, URLs inside `url()` redacted, bounded.
fn css_value(raw: &str) -> String {
    let mut value = raw.trim();
    if let Some(stripped) = value.strip_suffix("!important") {
        value = stripped.trim_end();
    }
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.to_ascii_lowercase().find("url(") {
        let (head, tail) = rest.split_at(at + 4);
        out.push_str(head);
        let end = tail.find(')').unwrap_or(tail.len());
        let inner = tail[..end].trim();
        let quote = inner.chars().next().filter(|c| matches!(c, '"' | '\''));
        let url = inner.trim_matches(|c| matches!(c, '"' | '\''));
        let redacted = if let Some(data) = url.strip_prefix("data:") {
            format!("data:{},…", data.split([';', ',']).next().unwrap_or(""))
        } else {
            redact_url(url)
        };
        if let Some(quote) = quote {
            out.push(quote);
            out.push_str(&redacted);
            out.push(quote);
        } else {
            out.push_str(&redacted);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    if out.chars().count() > CASCADE_VALUE_CHARS {
        out = out.chars().take(CASCADE_VALUE_CHARS).collect::<String>() + "…";
    }
    out
}

/// One declaration that takes part in the cascade of a property.
struct Declaration<'a> {
    value: String,
    important: bool,
    selector: String,
    origin: &'static str,
    source: Value,
    media: Option<String>,
    layer: Option<String>,
    /// The authored shorthand that set this longhand, and its value as written.
    via: Option<(String, String)>,
    /// The style block it comes from (to find the authored shorthand).
    style: &'a Value,
    /// Identity of that block inside one owner.
    block: usize,
}

fn authored(property: &Value) -> bool {
    property["range"].is_object()
}

fn live(property: &Value) -> bool {
    property["disabled"] != json!(true) && property["parsedOk"] != json!(false)
}

/// The authored shorthand of the block that sets the longhand `name`.
fn covering_shorthand<'a>(style: &'a Value, name: &str) -> Option<&'a Value> {
    style["cssProperties"]
        .as_array()?
        .iter()
        .rev()
        .filter(|candidate| authored(candidate) && live(candidate))
        .find(|candidate| {
            let listed = candidate["longhandProperties"]
                .as_array()
                .is_some_and(|longhands| {
                    longhands.iter().any(|l| l["name"].as_str() == Some(name))
                });
            listed
                || candidate["name"]
                    .as_str()
                    .and_then(style_shorthand)
                    .is_some_and(|longhands| longhands.iter().any(|longhand| longhand == name))
        })
}

/// What one style block declares for `name`: `(value, important, line, via)`.
///
/// DevTools lists the declarations of the source (with a `range`) and then the CSSOM view of
/// the same block (no `range`): shorthands expanded to longhands, values resolved, and a
/// shorthand written with `var()` leaving its longhands empty. The authored declaration is
/// the one reported; a longhand set through a shorthand is reported with that shorthand.
type BlockDeclaration = (String, bool, Option<u64>, Option<(String, String)>);

fn block_declaration(style: &Value, name: &str) -> Option<BlockDeclaration> {
    let properties = style["cssProperties"].as_array()?;
    let important_of = |property: &Value| {
        property["important"] == json!(true)
            || property["value"]
                .as_str()
                .is_some_and(|value| value.trim_end().ends_with("!important"))
    };
    let text = |property: &Value| {
        property["value"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let named = |property: &&Value| property["name"].as_str() == Some(name) && live(property);
    if let Some(own) = properties.iter().rev().filter(named).find(|p| authored(p)) {
        if text(own).is_empty() {
            return None;
        }
        return Some((
            text(own),
            important_of(own),
            own["range"]["startLine"].as_u64(),
            None,
        ));
    }
    let copy = properties.iter().rev().find(named);
    let shorthand = covering_shorthand(style, name);
    match (copy, shorthand) {
        (copy, Some(shorthand)) => {
            let listed = shorthand["longhandProperties"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|longhand| longhand["name"].as_str() == Some(name))
                .map(text);
            let value = copy
                .map(text)
                .filter(|value| !value.is_empty())
                .or(listed.filter(|value| !value.is_empty() && value != "initial"))
                .unwrap_or_else(|| text(shorthand));
            if value.is_empty() {
                return None;
            }
            let via = (
                shorthand["name"].as_str().unwrap_or_default().to_string(),
                css_value(&text(shorthand)),
            );
            Some((
                value,
                important_of(shorthand) || copy.is_some_and(important_of),
                shorthand["range"]["startLine"].as_u64(),
                Some(via),
            ))
        }
        (Some(copy), None) if !text(copy).is_empty() => {
            Some((text(copy), important_of(copy), None, None))
        }
        _ => None,
    }
}

fn rule_source(rule: &Value, line: Option<u64>, sheets: &BTreeMap<String, CascadeSheet>) -> Value {
    if rule["origin"] == json!("user-agent") {
        return json!({"sheet": "user-agent"});
    }
    let line = line.or_else(|| rule["selectorList"]["range"]["startLine"].as_u64());
    let sheet = rule["styleSheetId"].as_str().and_then(|id| sheets.get(id));
    let offset = sheet
        .filter(|sheet| sheet.inline)
        .map_or(0, |sheet| sheet.start_line as u64);
    let mut source = match sheet {
        Some(sheet) if !sheet.inline => match sheet.url.as_deref().filter(|url| !url.is_empty()) {
            Some(url) => json!({"url": redact_url(url)}),
            None => json!({"sheet": "stylesheet"}),
        },
        Some(_) => json!({"sheet": "<style>"}),
        None => json!({"sheet": "stylesheet"}),
    };
    if let Some(line) = line {
        source["line"] = json!(line + 1 + offset);
    }
    source
}

/// The declarations of `name` in one owner (the element, or an ancestor for inherited
/// properties), weakest first: presentational attributes, the matched rules in Blink's
/// order, then the `style` attribute.
fn declarations<'a>(
    owner: &'a Value,
    name: &str,
    sheets: &BTreeMap<String, CascadeSheet>,
) -> Vec<Declaration<'a>> {
    let mut out = Vec::new();
    let mut block = 0usize;
    let mut push = |style: &'a Value,
                    selector: String,
                    origin: &'static str,
                    rule: Option<&'a Value>,
                    out: &mut Vec<Declaration<'a>>| {
        block += 1;
        {
            let Some((value, important, line, via)) = block_declaration(style, name) else {
                return;
            };
            let (source, media, layer) = match rule {
                Some(rule) => {
                    let media: Vec<&str> = rule["media"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|media| media["source"] == json!("mediaRule"))
                        .filter_map(|media| media["text"].as_str())
                        .collect();
                    let layers: Vec<&str> = rule["layers"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|layer| layer["text"].as_str())
                        .collect();
                    (
                        rule_source(rule, line, sheets),
                        (!media.is_empty()).then(|| media.join(" and ")),
                        (!layers.is_empty()).then(|| layers.join(".")),
                    )
                }
                None => (json!({"sheet": selector}), None, None),
            };
            out.push(Declaration {
                value: css_value(&value),
                important,
                via,
                selector: selector.clone(),
                origin,
                source,
                media,
                layer,
                style,
                block,
            });
        }
    };
    if owner["attributesStyle"].is_object() {
        push(
            &owner["attributesStyle"],
            "attribute".to_string(),
            "attribute",
            None,
            &mut out,
        );
    }
    for matched in owner["matchedCSSRules"].as_array().into_iter().flatten() {
        let rule = &matched["rule"];
        let origin = match rule["origin"].as_str() {
            Some("user-agent") => "user-agent",
            Some("injected") => "injected",
            Some("inspector") => "inspector",
            _ => "author",
        };
        let selector: String = rule["selectorList"]["text"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(CASCADE_VALUE_CHARS)
            .collect();
        push(&rule["style"], selector, origin, Some(rule), &mut out);
    }
    if owner["inlineStyle"].is_object() {
        push(
            &owner["inlineStyle"],
            "style attribute".to_string(),
            "inline",
            None,
            &mut out,
        );
    }
    out
}

struct Lookup<'a> {
    /// Strongest first; the first one is the winner.
    ranked: Vec<Declaration<'a>>,
    /// The ancestor the value is inherited from.
    from: Option<String>,
}

fn lookup<'a>(input: &CascadeInput<'a>, name: &str) -> Option<Lookup<'a>> {
    let rank = |list: Vec<Declaration<'a>>| -> Vec<Declaration<'a>> {
        let mut indexed: Vec<(usize, Declaration<'a>)> = list.into_iter().enumerate().collect();
        indexed
            .sort_by_key(|(index, declaration)| std::cmp::Reverse((declaration.important, *index)));
        indexed
            .into_iter()
            .map(|(_, declaration)| declaration)
            .collect()
    };
    let own = declarations(input.matched, name, input.sheets);
    if !own.is_empty() {
        return Some(Lookup {
            ranked: rank(own),
            from: None,
        });
    }
    if !inherits(name) {
        return None;
    }
    for (index, entry) in input.matched["inherited"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let found = declarations(entry, name, input.sheets);
        if !found.is_empty() {
            return Some(Lookup {
                ranked: rank(found),
                from: Some(
                    input
                        .ancestors
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| format!("ancestor {}", index + 1)),
                ),
            });
        }
    }
    None
}

fn variable_names(value: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = value;
    while let Some(at) = rest.find("var(") {
        rest = &rest[at + 4..];
        let name: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        if name.starts_with("--") && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn variables(input: &CascadeInput<'_>, value: &str) -> Vec<Value> {
    let mut queue = variable_names(value);
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    while !queue.is_empty() && out.len() < CASCADE_VARIABLES {
        let name = queue.remove(0);
        if seen.contains(&name) {
            continue;
        }
        seen.push(name.clone());
        match lookup(input, &name) {
            Some(found) => {
                let winner = &found.ranked[0];
                let mut entry =
                    json!({"name": name, "value": winner.value, "selector": winner.selector});
                if let Some(from) = &found.from {
                    entry["from"] = json!(from);
                }
                entry["source"] = winner.source.clone();
                queue.extend(variable_names(&winner.value));
                out.push(entry);
            }
            None => out.push(json!({"name": name, "undefined": true})),
        }
    }
    out
}

fn computed_value(input: &CascadeInput<'_>, name: &str) -> Value {
    input
        .computed
        .get(name)
        .and_then(Value::as_str)
        .map_or(Value::Null, |value| json!(css_value(value)))
}

fn beaten_json(declaration: &Declaration<'_>, folded: Option<&str>) -> Value {
    let (value, via) = match (&declaration.via, folded) {
        // Folding a shorthand: the beaten shorthand is reported as it was written.
        (Some((shorthand, authored)), Some(name)) if shorthand == name => (authored.clone(), None),
        (via, _) => (
            declaration.value.clone(),
            via.as_ref().map(|(name, _)| name),
        ),
    };
    let mut item = json!({"value": value, "selector": declaration.selector,
                          "source": declaration.source});
    if let Some(via) = via {
        item["via"] = json!(via);
    }
    if declaration.important {
        item["important"] = json!(true);
    }
    item
}

fn property_entry(input: &CascadeInput<'_>, name: &str, layered: &mut bool) -> Value {
    let mut entry = json!({"property": name, "computed": computed_value(input, name)});
    let Some(found) = lookup(input, name) else {
        entry["origin"] = json!("default");
        return entry;
    };
    *layered |= found
        .ranked
        .iter()
        .any(|declaration| declaration.layer.is_some());
    let winner = &found.ranked[0];
    // A longhand whose shorthand was written with var(): the shorthand is the declaration.
    let value = match &winner.via {
        Some((_, authored)) if winner.value.contains("var(") || authored.contains("var(") => {
            authored.clone()
        }
        _ => winner.value.clone(),
    };
    entry["value"] = json!(value);
    if let Some((shorthand, _)) = &winner.via {
        entry["via"] = json!(shorthand);
    }
    if winner.important {
        entry["important"] = json!(true);
    }
    entry["selector"] = json!(winner.selector);
    entry["origin"] = json!(if found.from.is_some() {
        "inherited"
    } else {
        winner.origin
    });
    if let Some(from) = &found.from {
        entry["from"] = json!(from);
    }
    entry["source"] = winner.source.clone();
    if let Some(media) = &winner.media {
        entry["media"] = json!(media);
    }
    if let Some(layer) = &winner.layer {
        entry["layer"] = json!(layer);
    }
    // The browser's own defaults are not what an author is fighting: they are listed only
    // when the winner is itself a browser default.
    let rivals: Vec<&Declaration<'_>> = found.ranked[1..]
        .iter()
        .filter(|declaration| winner.origin == "user-agent" || declaration.origin != "user-agent")
        .collect();
    if found.from.is_none() && !rivals.is_empty() {
        let beaten: Vec<Value> = rivals
            .iter()
            .take(CASCADE_OVERRIDDEN)
            .map(|declaration| beaten_json(declaration, None))
            .collect();
        if rivals.len() > CASCADE_OVERRIDDEN {
            entry["overriddenCount"] = json!(rivals.len());
        }
        entry["overridden"] = json!(beaten);
    }
    let resolved = variables(input, &value);
    if !resolved.is_empty() {
        entry["variables"] = json!(resolved);
    }
    entry
}

/// A requested shorthand whose longhands were all set by one declaration block that wrote
/// the shorthand itself: one entry with the authored value.
fn folded_entry(input: &CascadeInput<'_>, property: &CascadeProperty) -> Option<Value> {
    if property.longhands.len() < 2 {
        return None;
    }
    let mut winners = Vec::new();
    let mut beaten: Vec<Value> = Vec::new();
    for (index, longhand) in property.longhands.iter().enumerate() {
        let found = lookup(input, longhand)?;
        if found.from.is_some() {
            return None;
        }
        let mut ranked = found.ranked.into_iter();
        winners.push(ranked.next()?);
        if index == 0 {
            beaten = ranked
                .filter(|declaration| declaration.origin != "user-agent")
                .take(CASCADE_OVERRIDDEN)
                .map(|declaration| beaten_json(&declaration, Some(&property.name)))
                .collect();
        }
    }
    let first = &winners[0];
    let same = winners.iter().all(|winner| {
        winner.block == first.block
            && winner.selector == first.selector
            && winner.origin == first.origin
    });
    if !same {
        return None;
    }
    let authored = first.style["cssProperties"]
        .as_array()?
        .iter()
        .rev()
        .find(|candidate| {
            candidate["name"].as_str() == Some(property.name.as_str())
                && candidate["disabled"] != json!(true)
        })?;
    let computed: Vec<String> = property
        .longhands
        .iter()
        .filter_map(|longhand| input.computed.get(longhand).and_then(Value::as_str))
        .map(css_value)
        .collect();
    let source = first.source.clone();
    let value = css_value(authored["value"].as_str().unwrap_or_default());
    let mut entry = json!({
        "property": property.name,
        "computed": computed.join(" "),
        "value": value,
    });
    if first.important {
        entry["important"] = json!(true);
    }
    entry["selector"] = json!(first.selector);
    entry["origin"] = json!(first.origin);
    entry["source"] = source;
    if let Some(media) = &first.media {
        entry["media"] = json!(media);
    }
    if let Some(layer) = &first.layer {
        entry["layer"] = json!(layer);
    }
    if !beaten.is_empty() {
        entry["overridden"] = json!(beaten);
    }
    let resolved = variables(input, &value);
    if !resolved.is_empty() {
        entry["variables"] = json!(resolved);
    }
    Some(entry)
}

/// Spec 049 R03: for each property, the declaration that won (value, selector, origin,
/// stylesheet and line), the ones it beat, inheritance and the `var()` chain.
pub fn cascade_report(input: &CascadeInput<'_>, properties: &[CascadeProperty]) -> Value {
    let mut layered = false;
    let mut out = Vec::new();
    for property in properties {
        if let Some(entry) = folded_entry(input, property) {
            layered |= entry.get("layer").is_some();
            out.push(entry);
            continue;
        }
        for longhand in &property.longhands {
            out.push(property_entry(input, longhand, &mut layered));
        }
    }
    let mut report = json!({"element": input.element, "properties": out});
    if layered {
        report["note"] = json!(
            "@layer rules take part: the winner follows Blink's matched-rule order; !important across layers is not re-derived"
        );
    }
    report
}

// ---------- reference ----------

/// How a reference image maps onto a capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReferenceFit {
    /// The reference is `scale`× the capture (a @2x/@3x mockup) and is reduced first.
    pub scale: u32,
    /// The area compared (top-left of both images), in capture pixels.
    pub width: u32,
    pub height: u32,
    pub size_mismatch: bool,
}

pub fn reference_fit(reference: (u32, u32), capture: (u32, u32)) -> ReferenceFit {
    for scale in 1..=3u32 {
        if reference == (capture.0 * scale, capture.1 * scale) {
            return ReferenceFit {
                scale,
                width: capture.0,
                height: capture.1,
                size_mismatch: false,
            };
        }
    }
    ReferenceFit {
        scale: 1,
        width: reference.0.min(capture.0),
        height: reference.1.min(capture.1),
        size_mismatch: true,
    }
}

/// Reduce an image by an integer factor (box filter).
pub fn downscale_image(image: &CaptureImage, factor: u32) -> Result<CaptureImage, CommandError> {
    if factor <= 1 {
        return Ok(image.clone());
    }
    if !image.width.is_multiple_of(factor) || !image.height.is_multiple_of(factor) {
        return Err(CommandError::invalid_capture_image(format!(
            "{}x{} is not a multiple of {factor}",
            image.width, image.height
        )));
    }
    let (width, height) = (image.width / factor, image.height / factor);
    let samples = factor * factor;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 4];
            for dy in 0..factor {
                let row = ((y * factor + dy) * image.width + x * factor) as usize * 4;
                for dx in 0..factor as usize {
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += image.rgba[row + dx * 4 + channel] as u32;
                    }
                }
            }
            rgba.extend(sum.map(|total| ((total + samples / 2) / samples) as u8));
        }
    }
    CaptureImage::new(width, height, rgba)
}

/// A group of differing pixels (image pixels, tight bounding box).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: u64,
}

/// Group differing pixels (`mask`, row-major) into regions: cells of `cell` px that
/// contain a difference are joined with their eight neighbours. Largest first; returns
/// the first `limit` regions and how many there are.
pub fn diff_regions(
    mask: &[bool],
    width: u32,
    height: u32,
    cell: u32,
    limit: usize,
) -> (Vec<DiffRegion>, usize) {
    let cell = cell.max(1);
    if width == 0 || height == 0 || mask.len() < (width as usize) * (height as usize) {
        return (Vec::new(), 0);
    }
    let (columns, rows) = (
        width.div_ceil(cell) as usize,
        height.div_ceil(cell) as usize,
    );
    // Per cell: differing pixels and their tight bounds.
    let mut cells = vec![(0u64, u32::MAX, u32::MAX, 0u32, 0u32); columns * rows];
    for y in 0..height {
        let row = (y * width) as usize;
        for x in 0..width {
            if mask[row + x as usize] {
                let entry = &mut cells[(y / cell) as usize * columns + (x / cell) as usize];
                entry.0 += 1;
                entry.1 = entry.1.min(x);
                entry.2 = entry.2.min(y);
                entry.3 = entry.3.max(x);
                entry.4 = entry.4.max(y);
            }
        }
    }
    let mut seen = vec![false; cells.len()];
    let mut regions = Vec::new();
    for start in 0..cells.len() {
        if seen[start] || cells[start].0 == 0 {
            continue;
        }
        let mut stack = vec![start];
        seen[start] = true;
        let (mut pixels, mut x0, mut y0, mut x1, mut y1) = (0u64, u32::MAX, u32::MAX, 0u32, 0u32);
        while let Some(index) = stack.pop() {
            let entry = cells[index];
            pixels += entry.0;
            x0 = x0.min(entry.1);
            y0 = y0.min(entry.2);
            x1 = x1.max(entry.3);
            y1 = y1.max(entry.4);
            let (column, row) = ((index % columns) as i64, (index / columns) as i64);
            for dy in -1..=1i64 {
                for dx in -1..=1i64 {
                    let (c, r) = (column + dx, row + dy);
                    if c < 0 || r < 0 || c >= columns as i64 || r >= rows as i64 {
                        continue;
                    }
                    let next = r as usize * columns + c as usize;
                    if !seen[next] && cells[next].0 > 0 {
                        seen[next] = true;
                        stack.push(next);
                    }
                }
            }
        }
        regions.push(DiffRegion {
            x: x0,
            y: y0,
            width: x1 - x0 + 1,
            height: y1 - y0 + 1,
            pixels,
        });
    }
    regions.sort_by(|a, b| {
        b.pixels
            .cmp(&a.pixels)
            .then(a.y.cmp(&b.y))
            .then(a.x.cmp(&b.x))
    });
    let total = regions.len();
    regions.truncate(limit);
    (regions, total)
}

#[cfg(test)]
#[path = "canopy_agents_tests.rs"]
mod tests;
