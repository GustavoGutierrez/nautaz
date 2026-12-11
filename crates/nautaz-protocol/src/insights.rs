//! Spec 051 (I01–I06): `insights`, performance findings computed in pure Rust.
//!
//! The engine fills an [`InsightsInput`] from the `metrics` probe (Navigation and Resource
//! Timing, the LCP entry, `layout-shift` sources, Event Timing, the images on the page),
//! the response headers of the space's `resources` buffer and, when the space has one,
//! the summary of its last `trace`. [`build_insights`] turns it into findings with a
//! stable `id`, the affected `metric`, the measured `evidence`, `estimatedSavingsMs` only
//! when the data gives it (never an invented 0) and a `hint`. D1: no Lighthouse and no
//! 0–100 score; every threshold is documented next to its rule.
//!
//! `insights {crux:true}` adds the field data of `crux` in its own block ([`crux_block`]);
//! `save`/`against` compare two readings by finding ([`insights_changes`]), with the same
//! shape as Canopy `against` (spec 049).

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const DEFAULT_INSIGHTS_LIMIT: u32 = 50;
pub const MAX_INSIGHTS_LIMIT: u32 = 200;
/// Saved readings per space for `against` (oldest dropped first).
pub const MAX_SAVED_INSIGHTS: usize = 8;
/// Relative change of a finding's magnitude below which `against` says `unchanged`.
pub const INSIGHTS_VERDICT_TOLERANCE: f64 = 0.05;

/// One insight rule: stable id, the metric it affects and what fires it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct InsightRule {
    pub id: &'static str,
    pub metric: &'static str,
    pub threshold: &'static str,
}

/// I04: the rule inventory, in report order.
pub const INSIGHT_RULES: [InsightRule; 8] = [
    InsightRule {
        id: "lcpBreakdown",
        metric: "lcp",
        threshold: "LCP above 2500 ms (web.dev good bound)",
    },
    InsightRule {
        id: "renderBlocking",
        metric: "fcp",
        threshold: "renderBlockingStatus=blocking and at least 50 ms of load time",
    },
    InsightRule {
        id: "documentLatency",
        metric: "ttfb",
        threshold: "redirects, TTFB above 600 ms, or an uncompressed document above 1400 bytes",
    },
    InsightRule {
        id: "imageDelivery",
        metric: "lcp",
        threshold: "natural pixels above 1.5x the displayed pixels at the device pixel ratio, wasting at least 4096 bytes when the size is known",
    },
    InsightRule {
        id: "clsCulprits",
        metric: "cls",
        threshold: "an element's share of layout shifts at least 0.05",
    },
    InsightRule {
        id: "longTaskAttribution",
        metric: "tbt",
        threshold: "main-thread tasks of 50 ms or more in the trace, by script and function",
    },
    InsightRule {
        id: "thirdParties",
        metric: "tbt",
        threshold: "another registrable domain with at least 51200 bytes or 50 ms of long tasks",
    },
    InsightRule {
        id: "cacheHeaders",
        metric: "repeatVisit",
        threshold: "static resource downloaded with a cache lifetime under 30 days (headers known)",
    },
];

pub fn insight_rule(id: &str) -> Option<&'static InsightRule> {
    INSIGHT_RULES.iter().find(|rule| rule.id == id)
}

// ---------- inputs ----------

/// An element as the engine names it: ref (spec 007), AX role and name, and a verified
/// selector when it has one. Only role+name or the selector go into a finding's identity.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementRef {
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
}
impl ElementRef {
    /// Identity without the ref: selector, else role+name, else the ref as a last resort.
    pub fn canonical(&self) -> String {
        if let Some(selector) = &self.selector {
            return format!("selector:{selector}");
        }
        if self.role.is_some() || self.name.is_some() {
            return format!(
                "role:{}|name:{}",
                self.role.as_deref().unwrap_or_default(),
                self.name.as_deref().unwrap_or_default()
            );
        }
        format!("ref:{}", self.reference.as_deref().unwrap_or_default())
    }
}

/// Navigation Timing of the document (milliseconds from navigation start).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationTiming {
    pub response_start: f64,
    #[serde(default)]
    pub redirect_start: Option<f64>,
    #[serde(default)]
    pub redirect_end: Option<f64>,
    #[serde(default)]
    pub redirect_count: u32,
    #[serde(default)]
    pub encoded_body_size: Option<u64>,
    #[serde(default)]
    pub decoded_body_size: Option<u64>,
    /// `Content-Encoding` of the document from the `resources` buffer (`None` = unknown;
    /// `""`/`identity` = not compressed).
    #[serde(default)]
    pub content_encoding: Option<String>,
}

/// One Resource Timing entry, plus the cache header when the engine knows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceTiming {
    pub name: String,
    pub start_time: f64,
    #[serde(default)]
    pub request_start: Option<f64>,
    #[serde(default)]
    pub response_start: Option<f64>,
    pub response_end: f64,
    #[serde(default)]
    pub transfer_size: Option<u64>,
    #[serde(default)]
    pub encoded_body_size: Option<u64>,
    #[serde(default)]
    pub decoded_body_size: Option<u64>,
    #[serde(default)]
    pub initiator_type: String,
    #[serde(default)]
    pub render_blocking_status: Option<String>,
    /// `Cache-Control` of the response (`None` with `headersKnown` = no header).
    #[serde(default)]
    pub cache_control: Option<String>,
    /// The engine saw this response's headers (the `resources` buffer has it).
    #[serde(default)]
    pub headers_known: bool,
}

/// The last `largest-contentful-paint` entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LcpEntry {
    pub start_time: f64,
    /// Image URL; `None` for text.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub size: Option<f64>,
    #[serde(default)]
    pub element: Option<ElementRef>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ShiftRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One `LayoutShift.sources` item.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShiftSource {
    #[serde(default)]
    pub element: Option<ElementRef>,
    #[serde(default)]
    pub previous_rect: Option<ShiftRect>,
    #[serde(default)]
    pub current_rect: Option<ShiftRect>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutShiftEntry {
    pub start_time: f64,
    pub value: f64,
    #[serde(default)]
    pub had_recent_input: bool,
    #[serde(default)]
    pub sources: Vec<ShiftSource>,
}

/// One Event Timing entry (`event` observer, `durationThreshold` 16).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventTimingEntry {
    pub name: String,
    #[serde(default)]
    pub interaction_id: u64,
    pub start_time: f64,
    pub processing_start: f64,
    pub processing_end: f64,
    pub duration: f64,
    #[serde(default)]
    pub target: Option<ElementRef>,
}

/// An `<img>` on the page with its intrinsic and displayed size (CSS px).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageObservation {
    #[serde(default)]
    pub element: Option<ElementRef>,
    pub url: String,
    pub natural_width: u32,
    pub natural_height: u32,
    pub display_width: f64,
    pub display_height: f64,
    /// Bytes transferred (`None` when Resource Timing hides it).
    #[serde(default)]
    pub transfer_size: Option<u64>,
}

/// A long task of the trace with the script and function that ran it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LongTaskInput {
    pub start_ms: f64,
    pub duration_ms: f64,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub function: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub column: Option<u32>,
}

/// Everything the rules read. The engine fills what it measured and leaves the rest
/// empty: a rule without its data reports `noData` in the coverage instead of guessing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightsInput {
    /// The page URL (decides first and third parties; redacted in the report).
    pub url: String,
    #[serde(default = "default_dpr")]
    pub dpr: f64,
    #[serde(default)]
    pub navigation: Option<NavigationTiming>,
    #[serde(default)]
    pub fcp: Option<f64>,
    #[serde(default)]
    pub lcp: Option<LcpEntry>,
    #[serde(default)]
    pub resources: Vec<ResourceTiming>,
    #[serde(default)]
    pub images: Vec<ImageObservation>,
    #[serde(default)]
    pub layout_shifts: Vec<LayoutShiftEntry>,
    #[serde(default)]
    pub event_timings: Vec<EventTimingEntry>,
    /// `None` = the space has no trace (`longTaskAttribution` needs one).
    #[serde(default)]
    pub long_tasks: Option<Vec<LongTaskInput>>,
}

fn default_dpr() -> f64 {
    1.0
}

// ---------- query ----------

/// The `insights` command (read-only, no lease).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InsightsQuery {
    /// Empty in a plan step (the plan's space is used).
    #[serde(default)]
    pub space: String,
    /// I05: add the field data of `crux` for the page URL.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub crux: bool,
    /// `crux` form factor (`PHONE` default, `DESKTOP`, `TABLET`); only with `crux:true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_factor: Option<String>,
    /// Only these rules (default: all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<String>>,
    /// I06: remember this reading under a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save: Option<String>,
    /// I06: compare with a reading saved earlier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub against: Option<String>,
    /// Findings listed (1..=[`MAX_INSIGHTS_LIMIT`], default [`DEFAULT_INSIGHTS_LIMIT`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Plan step: store the result in this variable.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}
impl InsightsQuery {
    pub fn for_space(space: &str) -> Self {
        Self {
            space: space.to_string(),
            crux: false,
            form_factor: None,
            rules: None,
            save: None,
            against: None,
            limit: None,
            as_var: None,
        }
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.space.is_empty() || self.space.len() > 128 {
            return Err(CommandError::invalid_argument(
                "insights requires a space (1-128 characters)",
            ));
        }
        if let Some(limit) = self.limit
            && !(1..=MAX_INSIGHTS_LIMIT).contains(&limit)
        {
            return Err(CommandError::invalid_argument(format!(
                "limit must be 1..={MAX_INSIGHTS_LIMIT}"
            )));
        }
        if let Some(form_factor) = &self.form_factor {
            if !self.crux {
                return Err(CommandError::invalid_argument(
                    "formFactor is only valid with crux:true",
                ));
            }
            FormFactor::parse(form_factor)?;
        }
        self.selected_rules()?;
        for name in [&self.save, &self.against].into_iter().flatten() {
            validate_check_name(name)?;
        }
        Ok(())
    }
    /// The rules to evaluate, in inventory order.
    pub fn selected_rules(&self) -> Result<Vec<&'static str>, CommandError> {
        let Some(list) = &self.rules else {
            return Ok(INSIGHT_RULES.iter().map(|rule| rule.id).collect());
        };
        if list.is_empty() {
            return Err(CommandError::invalid_argument(
                "rules must list at least one rule",
            ));
        }
        if let Some(unknown) = list.iter().find(|id| insight_rule(id).is_none()) {
            return Err(CommandError::invalid_argument(format!(
                "unknown insight rule {unknown:?}; rules: {}",
                INSIGHT_RULES.map(|r| r.id).join(", ")
            )));
        }
        Ok(INSIGHT_RULES
            .iter()
            .map(|rule| rule.id)
            .filter(|id| list.iter().any(|wanted| wanted == id))
            .collect())
    }
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_INSIGHTS_LIMIT)
    }
}

// ---------- findings and report ----------

/// One finding.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightFinding {
    /// `<rule>:<12 hex>`, stable across readings (rule + canonical locator, never a ref).
    pub id: String,
    pub rule: String,
    pub metric: String,
    /// What was measured (milliseconds, bytes, scores, URLs redacted).
    pub evidence: Value,
    /// Only when the data gives it; absent otherwise (never an invented 0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_savings_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_savings_bytes: Option<u64>,
    pub hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<ElementRef>,
    /// The quantity `against` compares (LCP ms, wasted bytes, CLS score…).
    #[serde(skip)]
    pub magnitude: f64,
}

/// 64-bit FNV-1a of `material` (identity, not a security hash).
fn stable_hash(material: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in material.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The id of a finding: rule + its canonical key (URL without query, element selector or
/// role+name, domain, or `page`).
pub fn insight_finding_id(rule: &str, key: &str) -> String {
    format!(
        "{rule}:{:012x}",
        stable_hash(&format!("{rule}\n{key}")) & 0xffff_ffff_ffff
    )
}

/// How far a rule could look.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCoverage {
    pub rule: &'static str,
    /// `evaluated` or `noData`.
    pub status: &'static str,
    /// Items checked (resources, images, tasks…).
    pub checked: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

/// The result of [`build_insights`].
#[derive(Debug, Clone, PartialEq)]
pub struct InsightsReport {
    pub url: String,
    /// Every finding, biggest measured savings first.
    pub findings: Vec<InsightFinding>,
    pub coverage: Vec<RuleCoverage>,
    pub lcp: Result<LcpAttribution, &'static str>,
    pub cls: ClsAttribution,
    pub inp: Result<InpAttribution, &'static str>,
    pub fcp: Option<f64>,
    pub ttfb: Option<f64>,
    pub limit: u32,
}

fn attribution_json<T: Serialize>(value: &Result<T, &'static str>) -> Value {
    match value {
        Ok(value) => {
            let mut json = serde_json::to_value(value).unwrap_or(Value::Null);
            json["available"] = json!(true);
            json
        }
        Err(reason) => json!({"available": false, "reason": reason}),
    }
}

impl InsightsReport {
    pub fn to_json(&self) -> Value {
        let limit = self.limit as usize;
        json!({
            "url": redact_url(&self.url),
            "lab": true,
            "findings": self.findings.iter().take(limit).collect::<Vec<_>>(),
            "findingsTotal": self.findings.len(),
            "truncated": self.findings.len() > limit,
            "coverage": self.coverage,
            "attribution": {
                "lcp": attribution_json(&self.lcp),
                "cls": {
                    "available": true,
                    "value": round_score(self.cls.value),
                    "shiftCount": self.cls.shift_count,
                    "elements": self.cls.elements.iter().take(10).map(|c| json!({
                        "element": c.element, "score": round_score(c.score), "shifts": c.shifts,
                    })).collect::<Vec<_>>(),
                    "unattributed": round_score(self.cls.unattributed),
                },
                "inp": attribution_json(&self.inp),
            },
        })
    }
    /// What `save` keeps (and `against` compares): id → rule and magnitude.
    pub fn record(&self) -> InsightsRecord {
        InsightsRecord {
            findings: self
                .findings
                .iter()
                .map(|f| {
                    (
                        f.id.clone(),
                        InsightsRecordItem {
                            rule: f.rule.clone(),
                            magnitude: f.magnitude,
                        },
                    )
                })
                .collect(),
        }
    }
    /// Lab value of a vital in this reading (for the crux block).
    fn lab_value(&self, vital: Vital) -> Option<f64> {
        match vital {
            Vital::Lcp => self.lcp.as_ref().ok().map(|l| l.lcp_ms),
            Vital::Cls => Some(round_score(self.cls.value)),
            Vital::Inp => self.inp.as_ref().ok().map(|i| i.value_ms),
            Vital::Fcp => self.fcp,
            Vital::Ttfb => self.ttfb,
        }
    }
}

pub(crate) fn round_score(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

/// I04: evaluate the selected rules over the input.
pub fn build_insights(
    input: &InsightsInput,
    query: &InsightsQuery,
) -> Result<InsightsReport, CommandError> {
    let rules = query.selected_rules()?;
    let lcp = lcp_attribution(input);
    let cls = cls_attribution(input);
    let inp = inp_attribution(input);
    let mut findings = Vec::new();
    let mut coverage = Vec::new();
    for rule in &rules {
        coverage.push(evaluate_rule(rule, input, &lcp, &cls, &mut findings));
    }
    let order = |rule: &str| {
        INSIGHT_RULES
            .iter()
            .position(|r| r.id == rule)
            .unwrap_or(99)
    };
    findings.sort_by(|a, b| {
        let savings = |f: &InsightFinding| f.estimated_savings_ms.unwrap_or(-1.0);
        savings(b)
            .total_cmp(&savings(a))
            .then_with(|| order(&a.rule).cmp(&order(&b.rule)))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(InsightsReport {
        url: input.url.clone(),
        findings,
        coverage,
        fcp: input.fcp.map(round_ms),
        ttfb: input
            .navigation
            .as_ref()
            .map(|n| round_ms(n.response_start)),
        lcp,
        cls,
        inp,
        limit: query.limit(),
    })
}

// ---------- I05: crux ----------

/// I05: the field data of `crux` next to the lab values of this reading. An error of
/// `crux` (`CRUX_NO_API_KEY`, `CRUX_NO_DATA`…) stays in this block and voids nothing else.
pub fn crux_block(report: &InsightsReport, crux: Result<&Value, &CommandError>) -> Value {
    match crux {
        Err(error) => json!({
            "kind": "field", "source": "crux", "available": false,
            "error": {"code": error.code, "message": error.message},
        }),
        Ok(result) => {
            let vitals: Vec<Value> = vitals_from_crux(result)
                .into_iter()
                .map(|field| {
                    let lab = report.lab_value(field.vital);
                    json!({
                        "vital": field.vital.metric_name(),
                        "field": {
                            "p75": field.value,
                            "rating": field.rating.map(Rating::as_str),
                            "reason": field.reason,
                        },
                        "lab": {
                            "value": lab,
                            "rating": lab.and_then(|v| rate(field.vital, v)).map(Rating::as_str),
                        },
                    })
                })
                .collect();
            json!({
                "kind": "field", "source": "crux", "available": true,
                "percentile": 75,
                "key": result["record"]["key"],
                "collectionPeriod": result["record"]["collectionPeriod"],
                "vitals": vitals,
            })
        }
    }
}

/// Put the crux block into a report's JSON (`crux`).
pub fn attach_crux(report: &mut Value, block: Value) {
    report["crux"] = block;
}

// ---------- I06: before/after ----------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InsightsRecordItem {
    pub rule: String,
    pub magnitude: f64,
}

/// A saved reading: finding id → rule and magnitude.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InsightsRecord {
    pub findings: BTreeMap<String, InsightsRecordItem>,
}

fn magnitude_verdict(before: f64, after: f64) -> &'static str {
    let tolerance = before.abs() * INSIGHTS_VERDICT_TOLERANCE;
    if after < before - tolerance {
        "improved"
    } else if after > before + tolerance {
        "regressed"
    } else {
        "unchanged"
    }
}

/// I06: per-finding verdicts (`fixed`, `improved`, `regressed`, `unchanged`) and an
/// overall one with the shape of Canopy `against` (spec 049): `verdict`, `fixed`, `new`,
/// `remaining`, plus `findings` with `before`/`after` magnitudes.
pub fn insights_changes(before: &InsightsRecord, after: &InsightsRecord) -> Value {
    let pair = |id: &str, rule: &str| json!({"id": id, "rule": rule});
    let (mut fixed, mut new, mut remaining, mut rows) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut improved, mut regressed) = (0usize, 0usize);
    for (id, old) in &before.findings {
        match after.findings.get(id) {
            None => {
                fixed.push(pair(id, &old.rule));
                rows.push(json!({"id": id, "rule": old.rule, "verdict": "fixed",
                    "before": old.magnitude, "after": Value::Null}));
            }
            Some(now) => {
                remaining.push(pair(id, &old.rule));
                let verdict = magnitude_verdict(old.magnitude, now.magnitude);
                improved += usize::from(verdict == "improved");
                regressed += usize::from(verdict == "regressed");
                rows.push(json!({"id": id, "rule": old.rule, "verdict": verdict,
                    "before": old.magnitude, "after": now.magnitude}));
            }
        }
    }
    for (id, now) in &after.findings {
        if !before.findings.contains_key(id) {
            new.push(pair(id, &now.rule));
            rows.push(json!({"id": id, "rule": now.rule, "verdict": "regressed",
                "before": Value::Null, "after": now.magnitude}));
        }
    }
    let verdict = if !new.is_empty() || regressed > 0 {
        "regressed"
    } else if remaining.is_empty() {
        if fixed.is_empty() { "clean" } else { "fixed" }
    } else if fixed.is_empty() && improved == 0 {
        "unchanged"
    } else {
        "improved"
    };
    json!({
        "verdict": verdict, "fixed": fixed, "new": new, "remaining": remaining,
        "findings": rows,
    })
}

/// The saved readings of one space, newest last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedInsights {
    entries: Vec<(String, InsightsRecord)>,
}
impl SavedInsights {
    pub fn save(&mut self, name: &str, record: InsightsRecord) {
        self.entries.retain(|(existing, _)| existing != name);
        self.entries.push((name.to_string(), record));
        if self.entries.len() > MAX_SAVED_INSIGHTS {
            self.entries.remove(0);
        }
    }
    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|(name, _)| name.as_str()).collect()
    }
    pub fn get(&self, name: &str) -> Result<&InsightsRecord, CommandError> {
        self.entries
            .iter()
            .find(|(existing, _)| existing == name)
            .map(|(_, record)| record)
            .ok_or_else(|| {
                let names = self.names();
                CommandError::new(
                    "INSIGHTS_NOT_FOUND",
                    if names.is_empty() {
                        format!("no saved insights {name:?}: run insights with save:{name:?} first")
                    } else {
                        format!("no saved insights {name:?}; saved: {}", names.join(", "))
                    },
                )
            })
    }
}

/// `capabilities.insights`.
pub fn insights_capability() -> Value {
    json!({
        "rules": INSIGHT_RULES,
        "lab": true,
        "crux": "crux:true (field data, its own block)",
        "against": {"verdicts": ["fixed", "improved", "regressed", "unchanged"], "maxSaved": MAX_SAVED_INSIGHTS},
        "defaultLimit": DEFAULT_INSIGHTS_LIMIT,
        "maxLimit": MAX_INSIGHTS_LIMIT,
        "estimatedSavings": "only when computable from measured data",
        "lighthouse": false,
        "score": false,
        "lease": false,
    })
}

#[cfg(test)]
#[path = "insights_tests.rs"]
mod tests;
