//! Spec 014: pure model of the inspector's SEO and Rendimiento tabs (no egui, no engine).
//!
//! The data are the engine's own results: `meta` (SEO sections and heuristic issues) and
//! `metrics` (F33 lab metrics) or `crux` (F34 field data). Nothing here invents a value:
//! a field the result does not carry stays `None` and the view says so. Page strings
//! (titles, descriptions, headings, JSON-LD types) are untrusted and only shown as text.

use crate::i18n::{Key, Locale, tr};
use nautaz_protocol::{InsightHint, Vital, VitalReading, insight_hint, vitals_from_metrics};
use serde_json::Value;

/// Headings shown in the outline (the engine already bounds the list).
pub const MAX_OUTLINE: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeoIssue {
    pub severity: Severity,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeoSummary {
    pub final_url: Option<String>,
    pub title: Option<String>,
    pub title_len: Option<u64>,
    pub description: Option<String>,
    pub description_len: Option<u64>,
    pub canonical: Option<String>,
    /// `false` when an effective robots directive says `noindex`/`none`.
    pub indexable: bool,
    /// Effective robots directives (meta robots + `X-Robots-Tag`), e.g. `noindex`.
    pub robots: Vec<String>,
    pub x_robots_tag: Option<String>,
    pub lang: Option<String>,
    pub hreflang_total: u64,
    pub hreflang_missing_x_default: bool,
    /// `og:*` / `twitter:*` fields (first value when the page repeats one).
    pub og: Vec<(String, String)>,
    pub twitter: Vec<(String, String)>,
    /// JSON-LD blocks: (types or `None` when unparsable, parsed ok).
    pub jsonld: Vec<(Option<String>, bool)>,
    pub h1_count: u64,
    pub outline: Vec<(u8, String)>,
    pub outline_truncated: bool,
    pub images: u64,
    pub images_without_alt: u64,
    /// Errors first, then warnings, then info (stable within a severity).
    pub issues: Vec<SeoIssue>,
}

/// Reads a `meta` result.
pub fn seo_summary(meta: &Value) -> SeoSummary {
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let basic = &meta["basic"];
    let robots_effective = meta["robots"]["effective"].as_object();
    let robots: Vec<String> = robots_effective
        .map(|flags| {
            flags
                .iter()
                .filter(|(_, on)| on.as_bool() == Some(true))
                .map(|(name, _)| name.clone())
                .collect()
        })
        .unwrap_or_default();
    let indexable = !robots.iter().any(|d| d == "noindex" || d == "none");
    // `og`/`twitter` are objects of name -> value or [values]; keys come sorted.
    let fields = |section: &Value| -> Vec<(String, String)> {
        section
            .as_object()
            .map(|map| {
                map.iter()
                    .filter_map(|(name, value)| {
                        let first = match value {
                            Value::Array(items) => items.first().and_then(Value::as_str),
                            other => other.as_str(),
                        };
                        first.map(|v| (name.clone(), v.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let jsonld = meta["jsonld"]["blocks"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .map(|block| {
                    let types = block["types"].as_array().and_then(|types| {
                        let names: Vec<&str> = types.iter().filter_map(Value::as_str).collect();
                        (!names.is_empty()).then(|| names.join(", "))
                    });
                    (types, block["ok"].as_bool() == Some(true))
                })
                .collect()
        })
        .unwrap_or_default();
    let headings = &meta["headings"];
    let outline_all: Vec<(u8, String)> = headings["outline"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|h| {
                    (
                        h["level"].as_u64().unwrap_or(0).min(6) as u8,
                        h["text"].as_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let outline_truncated =
        headings["truncated"].as_bool() == Some(true) || outline_all.len() > MAX_OUTLINE;
    let mut issues: Vec<SeoIssue> = meta["issues"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|i| SeoIssue {
                    severity: match i["severity"].as_str() {
                        Some("error") => Severity::Error,
                        Some("warning") => Severity::Warning,
                        _ => Severity::Info,
                    },
                    code: i["code"].as_str().unwrap_or_default().to_owned(),
                    message: i["message"].as_str().unwrap_or_default().to_owned(),
                })
                .collect()
        })
        .unwrap_or_default();
    issues.sort_by_key(|i| i.severity);
    SeoSummary {
        final_url: text(&basic["finalURL"]),
        title: text(&basic["title"]),
        title_len: basic["titleLength"].as_u64(),
        description: text(&basic["description"]),
        description_len: basic["descriptionLength"].as_u64(),
        canonical: text(&basic["canonical"]),
        indexable,
        robots,
        x_robots_tag: text(&meta["robots"]["xRobotsTag"]),
        lang: text(&basic["lang"]),
        hreflang_total: meta["hreflang"]["total"].as_u64().unwrap_or(0),
        hreflang_missing_x_default: meta["hreflang"]["missingXDefault"].as_bool() == Some(true),
        og: fields(&meta["og"]),
        twitter: fields(&meta["twitter"]),
        jsonld,
        h1_count: headings["h1Count"].as_u64().unwrap_or(0),
        outline: outline_all.into_iter().take(MAX_OUTLINE).collect(),
        outline_truncated,
        images: meta["images"]["count"].as_u64().unwrap_or(0),
        images_without_alt: meta["images"]["withoutAlt"].as_u64().unwrap_or(0),
        issues,
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResourceSummary {
    pub total: u64,
    pub errors: u64,
    pub bytes: u64,
    pub duration_ms: Option<f64>,
}

/// Lab metrics of one `metrics` result.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PerfSummary {
    pub vitals: Vec<VitalReading>,
    pub dom_content_loaded: Option<f64>,
    pub load: Option<f64>,
    pub heap_used: Option<f64>,
    pub heap_total: Option<f64>,
    pub navigation_type: Option<String>,
    pub resources: Option<ResourceSummary>,
}

pub fn perf_summary(metrics: &Value) -> PerfSummary {
    let find = |name: &str| {
        metrics["metrics"].as_array().and_then(|items| {
            items.iter().find(|m| {
                m["name"].as_str() == Some(name)
                    && m["available"].as_bool() == Some(true)
                    && m["valid"].as_bool() != Some(false)
            })
        })
    };
    let number = |name: &str| find(name).and_then(|m| m["value"].as_f64());
    let summary = &metrics["resources"]["summary"];
    let resources = summary.is_object().then(|| ResourceSummary {
        total: summary["total"].as_u64().unwrap_or(0),
        errors: summary["errors"].as_u64().unwrap_or(0),
        bytes: summary["receivedBytes"].as_u64().unwrap_or(0),
        duration_ms: summary["durationMs"].as_f64(),
    });
    PerfSummary {
        vitals: vitals_from_metrics(metrics),
        dom_content_loaded: number("domContentLoaded"),
        load: number("load"),
        heap_used: number("jsHeapUsed"),
        heap_total: number("jsHeapTotal"),
        navigation_type: find("navigationType")
            .and_then(|m| m["value"].as_str().map(str::to_owned)),
        resources,
    }
}

/// Value of a vital in its usual unit: CLS as a score with two decimals, times in ms
/// under one second and in seconds (one decimal) above. Locale decimal separator.
pub fn format_vital(locale: Locale, vital: Vital, value: f64) -> String {
    let text = match vital {
        Vital::Cls => format!("{value:.2}"),
        _ if value < 1000.0 => format!("{} ms", value.round() as u64),
        _ => format!("{:.1} s", value / 1000.0),
    };
    match locale {
        Locale::Es => text.replace('.', ","),
        Locale::En => text,
    }
}

/// "≤ 2.5 s · > 4 s" thresholds hint of a vital.
pub fn thresholds_hint(locale: Locale, vital: Vital) -> String {
    let (good, poor) = vital.thresholds();
    format!(
        "≤ {} · > {}",
        format_vital(locale, vital, good),
        format_vital(locale, vital, poor)
    )
}

/// When an on-demand fetch last ran: the page it read and the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchStamp {
    pub navigation_id: u64,
    pub at_ms: u64,
}

/// Automatic re-reads of the same page at the cadence (then only «Actualizar» or a new
/// navigation): a lab read costs a short probe on the UI thread (~300 ms for `metrics`,
/// whose observers wait for buffered entries), so LCP/CLS get two chances to settle.
pub const MAX_AUTO_READS: u32 = 2;

/// Whether the visible tab must fetch now. Only called while the tab is on screen; never
/// every frame: once per page (navigation id) when it is ready, on an explicit refresh,
/// and every `every_ms` (when given) while it stays visible, at most `MAX_AUTO_READS`
/// times per page (`auto_reads` already made for `last`'s page).
pub fn fetch_due(
    last: Option<FetchStamp>,
    navigation_id: u64,
    ready: bool,
    now_ms: u64,
    refresh: bool,
    every_ms: Option<u64>,
    auto_reads: u32,
) -> bool {
    if refresh {
        return true;
    }
    if !ready {
        return false;
    }
    match last {
        None => true,
        Some(stamp) if stamp.navigation_id != navigation_id => true,
        Some(stamp) => {
            auto_reads < MAX_AUTO_READS
                && every_ms.is_some_and(|every| now_ms.saturating_sub(stamp.at_ms) >= every)
        }
    }
}

// ---------- spec 051: insights (findings and attribution) ----------

/// Which inspector read a task runs (spec 016 task name `ui.<command>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObserveKind {
    /// `meta`, the SEO tab.
    Seo,
    /// `metrics`, the vitals of Rendimiento.
    Metrics,
    /// `insights`, the findings and attribution of Rendimiento (after `metrics`).
    Insights,
}
impl ObserveKind {
    pub fn task_name(self) -> &'static str {
        match self {
            Self::Seo => "ui.meta",
            Self::Metrics => "ui.metrics",
            Self::Insights => "ui.insights",
        }
    }
}

/// Whether the Rendimiento tab reads `insights` now: after a `metrics` read of a page
/// that `insights` has not read yet (one probe per frame, never both at once).
pub fn insights_due(metrics: Option<FetchStamp>, insights: Option<FetchStamp>) -> bool {
    match (metrics, insights) {
        (Some(m), Some(i)) => m.at_ms > i.at_ms,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Findings listed in the tab; the rest are counted (`nautaz cli insights` lists them all).
pub const MAX_INSIGHT_ROWS: usize = 12;
/// Characters of a finding's evidence line (full text on hover).
pub const EVIDENCE_CHARS: usize = 160;

/// One finding of an `insights` result, ready to draw.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InsightRow {
    pub id: String,
    pub rule: String,
    /// `lcp`, `cls`, `fcp`, `ttfb`, `tbt`, `repeatVisit`.
    pub metric: String,
    /// Selector, else role and accessible name (never the session ref).
    pub element: Option<String>,
    /// `key value · key value` of the measured evidence (untrusted page text inside).
    pub evidence: String,
    pub savings_ms: Option<f64>,
    pub savings_bytes: Option<u64>,
    /// The engine's English hint (agents read it); shown only for a rule the window
    /// does not know.
    pub hint: String,
    /// The translatable hint of a known rule (and LCP phase).
    pub hint_key: Option<Key>,
}

/// The `Key` of an insights hint (spec 051): the window translates by rule, the
/// protocol keeps the English text stable for agents.
pub fn hint_key(hint: InsightHint) -> Key {
    match hint {
        InsightHint::LcpTtfb => Key::HintLcpTtfb,
        InsightHint::LcpLoadDelay => Key::HintLcpLoadDelay,
        InsightHint::LcpLoadTime => Key::HintLcpLoadTime,
        InsightHint::LcpRenderDelay => Key::HintLcpRenderDelay,
        InsightHint::RenderBlocking => Key::HintRenderBlocking,
        InsightHint::DocumentLatency => Key::HintDocumentLatency,
        InsightHint::ImageDelivery => Key::HintImageDelivery,
        InsightHint::ClsCulprits => Key::HintClsCulprits,
        InsightHint::LongTask => Key::HintLongTask,
        InsightHint::ThirdParties => Key::HintThirdParties,
        InsightHint::CacheHeaders => Key::HintCacheHeaders,
    }
}

/// The hint of a finding in the window language; the engine text for an unknown rule.
pub fn hint_text(locale: Locale, row: &InsightRow) -> &str {
    match row.hint_key {
        Some(key) => tr(locale, key),
        None => &row.hint,
    }
}

/// One phase of an LCP or INP breakdown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Ttfb,
    LoadDelay,
    LoadTime,
    RenderDelay,
    InputDelay,
    Processing,
    Presentation,
}

/// LCP, CLS or INP attribution: value, element and phases (or why it is missing).
#[derive(Debug, Clone, PartialEq)]
pub struct Attribution {
    pub vital: Vital,
    /// `Err(reason)` when the engine could not attribute it (`no interaction`…).
    pub value: Result<f64, String>,
    pub element: Option<String>,
    /// Phases in order with their milliseconds (empty for CLS).
    pub phases: Vec<(Phase, f64)>,
    pub dominant: Option<Phase>,
    /// CLS: number of layout shifts; INP: the event type is in `event`.
    pub shifts: Option<u64>,
    pub event: Option<String>,
}

/// An `insights` result for the Rendimiento tab.
#[derive(Debug, Clone, PartialEq)]
pub struct InsightsSummary {
    pub findings: Vec<InsightRow>,
    /// Findings beyond [`MAX_INSIGHT_ROWS`] (and beyond the engine's `limit`).
    pub more: usize,
    pub attribution: Vec<Attribution>,
    /// The space had a trace: `longTaskAttribution`/`thirdParties` could use it.
    pub traced: bool,
}

/// How a finding or an attribution names its element.
pub fn element_label(element: &Value) -> Option<String> {
    if let Some(selector) = element["selector"].as_str().filter(|s| !s.is_empty()) {
        return Some(selector.to_owned());
    }
    match (element["role"].as_str(), element["name"].as_str()) {
        (Some(role), Some(name)) if !name.is_empty() => {
            Some(format!("{role} \u{201c}{name}\u{201d}"))
        }
        (Some(role), _) => Some(role.to_owned()),
        (None, Some(name)) if !name.is_empty() => Some(name.to_owned()),
        _ => None,
    }
}

fn evidence_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() != 0.0 => format!("{:.3}", f).trim_end_matches('0').to_owned(),
            Some(f) if n.is_f64() => format!("{}", f as i64),
            _ => n.to_string(),
        },
        Value::Array(items) if items.iter().all(Value::is_number) => items
            .iter()
            .map(evidence_value)
            .collect::<Vec<_>>()
            .join("\u{d7}"),
        Value::Array(items) => format!("[{}]", items.len()),
        Value::Object(map) => format!("{{{}}}", map.len()),
        Value::Bool(b) => b.to_string(),
        Value::Null => "\u{2014}".into(),
    }
}

/// `key value · key value` of a finding's evidence, cut at [`EVIDENCE_CHARS`].
pub fn evidence_summary(evidence: &Value) -> String {
    let text = match evidence.as_object() {
        Some(map) => map
            .iter()
            .map(|(key, value)| format!("{key} {}", evidence_value(value)))
            .collect::<Vec<_>>()
            .join(" \u{b7} "),
        None => evidence_value(evidence),
    };
    if text.chars().count() > EVIDENCE_CHARS {
        let mut cut: String = text.chars().take(EVIDENCE_CHARS - 1).collect();
        cut.push('\u{2026}');
        cut
    } else {
        text
    }
}

fn phase_from(name: &str) -> Option<Phase> {
    Some(match name {
        "ttfb" => Phase::Ttfb,
        "loadDelay" => Phase::LoadDelay,
        "loadTime" => Phase::LoadTime,
        "renderDelay" => Phase::RenderDelay,
        "inputDelay" => Phase::InputDelay,
        "processing" => Phase::Processing,
        "presentation" => Phase::Presentation,
        _ => return None,
    })
}

fn attribution(vital: Vital, a: &Value) -> Attribution {
    let missing = |reason: &str| Attribution {
        vital,
        value: Err(reason.to_owned()),
        element: None,
        phases: Vec::new(),
        dominant: None,
        shifts: None,
        event: None,
    };
    if !a.is_object() {
        return missing("not reported");
    }
    if a["available"] == false {
        return missing(a["reason"].as_str().unwrap_or("not reported"));
    }
    let phases = |pairs: &[(Phase, &str)], from: &Value| {
        pairs
            .iter()
            .filter_map(|(phase, key)| from[*key].as_f64().map(|ms| (*phase, ms)))
            .collect::<Vec<_>>()
    };
    let dominant = a["dominantPhase"].as_str().and_then(phase_from);
    match vital {
        Vital::Lcp => match a["lcpMs"].as_f64() {
            None => missing("not reported"),
            Some(value) => Attribution {
                vital,
                value: Ok(value),
                element: element_label(&a["element"]),
                phases: phases(
                    &[
                        (Phase::Ttfb, "ttfbMs"),
                        (Phase::LoadDelay, "loadDelayMs"),
                        (Phase::LoadTime, "loadTimeMs"),
                        (Phase::RenderDelay, "renderDelayMs"),
                    ],
                    &a["phases"],
                ),
                dominant,
                shifts: None,
                event: None,
            },
        },
        Vital::Inp => match a["valueMs"].as_f64() {
            None => missing("no interaction"),
            Some(value) => Attribution {
                vital,
                value: Ok(value),
                element: element_label(&a["target"]),
                phases: phases(
                    &[
                        (Phase::InputDelay, "inputDelayMs"),
                        (Phase::Processing, "processingMs"),
                        (Phase::Presentation, "presentationMs"),
                    ],
                    a,
                ),
                dominant,
                shifts: None,
                event: a["event"].as_str().map(str::to_owned),
            },
        },
        _ => Attribution {
            vital,
            value: Ok(a["value"].as_f64().unwrap_or(0.0)),
            element: element_label(&a["elements"][0]["element"]),
            phases: Vec::new(),
            dominant: None,
            shifts: a["shiftCount"].as_u64(),
            event: None,
        },
    }
}

/// Reads an `insights` result (spec 051).
pub fn insights_summary(value: &Value) -> InsightsSummary {
    let all = value["findings"].as_array().map_or(&[][..], Vec::as_slice);
    let findings: Vec<InsightRow> = all
        .iter()
        .take(MAX_INSIGHT_ROWS)
        .map(|f| InsightRow {
            id: f["id"].as_str().unwrap_or_default().to_owned(),
            rule: f["rule"].as_str().unwrap_or_default().to_owned(),
            metric: f["metric"].as_str().unwrap_or_default().to_owned(),
            element: element_label(&f["element"]),
            evidence: evidence_summary(&f["evidence"]),
            savings_ms: f["estimatedSavingsMs"].as_f64(),
            savings_bytes: f["estimatedSavingsBytes"].as_u64(),
            hint: f["hint"].as_str().unwrap_or_default().to_owned(),
            hint_key: f["rule"]
                .as_str()
                .and_then(|rule| insight_hint(rule, f["evidence"]["dominantPhase"].as_str()))
                .map(hint_key),
        })
        .collect();
    let total = value["findingsTotal"]
        .as_u64()
        .map_or(all.len(), |t| t as usize)
        .max(all.len());
    let a = &value["attribution"];
    InsightsSummary {
        more: total - findings.len(),
        findings,
        attribution: vec![
            attribution(Vital::Lcp, &a["lcp"]),
            attribution(Vital::Cls, &a["cls"]),
            attribution(Vital::Inp, &a["inp"]),
        ],
        traced: value["traced"] == true,
    }
}

/// «1,2 s · 402 KB» of a finding's estimated savings; `None` when the data give none.
pub fn savings_text(locale: Locale, row: &InsightRow) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(ms) = row.savings_ms {
        parts.push(format_vital(locale, Vital::Lcp, ms));
    }
    if let Some(bytes) = row.savings_bytes {
        parts.push(crate::inspector_model::format_size(locale, bytes as i64));
    }
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

/// Share of each phase in a breakdown (0..=1, summing to 1; empty when the total is 0).
pub fn phase_shares(phases: &[(Phase, f64)]) -> Vec<(Phase, f32)> {
    let total: f64 = phases.iter().map(|(_, ms)| ms.max(0.0)).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    phases
        .iter()
        .map(|(phase, ms)| (*phase, (ms.max(0.0) / total) as f32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_protocol::Rating;
    use serde_json::json;

    /// A real `meta` result (fixture page with SEO problems), trimmed to what is read.
    fn meta() -> Value {
        json!({
            "basic": {"canonical": "http://127.0.0.1/other", "description": null, "descriptionLength": null,
                      "finalURL": "http://127.0.0.1:39685/seo", "lang": null, "title": "Hi", "titleLength": 2},
            "headings": {"h1Count": 2, "outline": [{"level": 1, "text": "A"}, {"level": 1, "text": "B"}, {"level": 3, "text": "C"}], "truncated": false},
            "hreflang": {"missingXDefault": false, "total": 0},
            "images": {"count": 2, "withoutAlt": 1},
            "issues": [
                {"code": "MISSING_DESCRIPTION", "message": "no non-empty <meta name=\"description\">", "severity": "warning"},
                {"code": "SKIPPED_HEADING_LEVEL", "message": "1 heading level jump(s) of more than one", "severity": "info"},
                {"code": "NOINDEX", "message": "robots directives include noindex", "severity": "warning"},
                {"code": "INVALID_JSONLD", "message": "1 invalid block", "severity": "error"}
            ],
            "jsonld": {"blocks": [{"index": 0, "ok": true, "types": ["Article"]}, {"index": 1, "ok": false}], "count": 2, "invalid": 1},
            "og": {"og:title": "OG T", "og:image": ["https://cdn.test/a.png", "https://cdn.test/b.png"]},
            "twitter": {"twitter:card": "summary"},
            "robots": {"effective": {"noindex": true, "nofollow": false}, "xRobotsTag": "noarchive"}
        })
    }

    #[test]
    fn spec014_seo_summary_reads_every_section_without_inventing() {
        let s = seo_summary(&meta());
        assert_eq!(s.final_url.as_deref(), Some("http://127.0.0.1:39685/seo"));
        assert_eq!(s.title.as_deref(), Some("Hi"));
        assert_eq!(s.title_len, Some(2));
        assert_eq!(s.description, None);
        assert_eq!(s.description_len, None);
        assert_eq!(s.canonical.as_deref(), Some("http://127.0.0.1/other"));
        assert!(!s.indexable);
        assert_eq!(s.robots, vec!["noindex"]);
        assert_eq!(s.x_robots_tag.as_deref(), Some("noarchive"));
        assert_eq!(s.lang, None);
        assert_eq!(
            s.og,
            vec![
                ("og:image".to_owned(), "https://cdn.test/a.png".to_owned()),
                ("og:title".to_owned(), "OG T".to_owned())
            ]
        );
        assert_eq!(
            s.twitter,
            vec![("twitter:card".to_owned(), "summary".to_owned())]
        );
        assert_eq!(
            s.jsonld,
            vec![(Some("Article".to_owned()), true), (None, false)]
        );
        assert_eq!(s.h1_count, 2);
        assert_eq!(
            s.outline,
            vec![
                (1, "A".to_owned()),
                (1, "B".to_owned()),
                (3, "C".to_owned())
            ]
        );
        assert_eq!((s.images, s.images_without_alt), (2, 1));
        let order: Vec<(Severity, &str)> = s
            .issues
            .iter()
            .map(|i| (i.severity, i.code.as_str()))
            .collect();
        assert_eq!(
            order,
            vec![
                (Severity::Error, "INVALID_JSONLD"),
                (Severity::Warning, "MISSING_DESCRIPTION"),
                (Severity::Warning, "NOINDEX"),
                (Severity::Info, "SKIPPED_HEADING_LEVEL")
            ]
        );
        // An empty result is an empty, indexable summary (no robots directive seen).
        let empty = seo_summary(&json!({}));
        assert!(empty.indexable && empty.issues.is_empty() && empty.title.is_none());
    }

    #[test]
    fn spec014_perf_summary_reads_lab_metrics_and_keeps_reasons() {
        let metrics = json!({"lab": true, "metrics": [
            {"available": true, "name": "ttfb", "valid": true, "value": 900.0},
            {"available": true, "name": "domContentLoaded", "valid": true, "value": 23.6},
            {"available": true, "name": "load", "valid": true, "value": 73.5},
            {"available": true, "name": "navigationType", "valid": true, "value": "navigate"},
            {"available": true, "name": "lcp", "valid": true, "value": 4600.0},
            {"available": true, "name": "cls", "valid": true, "value": 0.3},
            {"available": false, "name": "inp", "reason": "no interaction", "valid": false, "value": null},
            {"available": true, "name": "jsHeapUsed", "valid": true, "value": 908605.0}
        ], "resources": {"summary": {"total": 5, "errors": 1, "receivedBytes": 477, "durationMs": 95}}});
        let p = perf_summary(&metrics);
        assert_eq!(p.vitals.len(), 5);
        assert_eq!(p.vitals[0].vital, Vital::Lcp);
        assert_eq!(p.vitals[0].rating, Some(Rating::Poor));
        assert_eq!(p.vitals[1].rating, Some(Rating::Poor));
        assert_eq!(p.vitals[2].reason.as_deref(), Some("no interaction"));
        assert_eq!(p.vitals[4].rating, Some(Rating::NeedsImprovement));
        assert_eq!(p.dom_content_loaded, Some(23.6));
        assert_eq!(p.load, Some(73.5));
        assert_eq!(p.navigation_type.as_deref(), Some("navigate"));
        assert_eq!(p.heap_used, Some(908605.0));
        // Not reported: no heap total, not 0.
        assert_eq!(p.heap_total, None);
        assert_eq!(
            p.resources,
            Some(ResourceSummary {
                total: 5,
                errors: 1,
                bytes: 477,
                duration_ms: Some(95.0)
            })
        );
        assert_eq!(perf_summary(&json!({})).resources, None);
    }

    #[test]
    fn spec014_fetch_happens_once_per_page_on_refresh_or_at_the_cadence() {
        let stamp = |nav, at| {
            Some(FetchStamp {
                navigation_id: nav,
                at_ms: at,
            })
        };
        // First time: only once the page is ready.
        assert!(!fetch_due(None, 1, false, 0, false, None, 0));
        assert!(fetch_due(None, 1, true, 0, false, None, 0));
        // Same page, no cadence: never again by itself (not per frame).
        for now in [1, 16, 1_000, 60_000] {
            assert!(!fetch_due(stamp(1, 0), 1, true, now, false, None, 0));
        }
        // A new navigation: again once it is ready.
        assert!(!fetch_due(stamp(1, 0), 2, false, 10, false, None, 0));
        assert!(fetch_due(stamp(1, 0), 2, true, 10, false, None, 0));
        // Explicit refresh, even while loading.
        assert!(fetch_due(stamp(1, 0), 1, false, 10, true, None, 0));
        // Modest cadence while visible.
        assert!(!fetch_due(
            stamp(1, 1_000),
            1,
            true,
            5_999,
            false,
            Some(5_000),
            0
        ));
        assert!(fetch_due(
            stamp(1, 1_000),
            1,
            true,
            6_000,
            false,
            Some(5_000),
            0
        ));
        assert!(!fetch_due(
            stamp(1, 1_000),
            1,
            false,
            9_000,
            false,
            Some(5_000),
            0
        ));
        // At most MAX_AUTO_READS automatic re-reads per page; refresh and navigation still do.
        let many = MAX_AUTO_READS;
        assert!(!fetch_due(
            stamp(1, 1_000),
            1,
            true,
            60_000,
            false,
            Some(5_000),
            many
        ));
        assert!(fetch_due(
            stamp(1, 1_000),
            1,
            true,
            60_000,
            true,
            Some(5_000),
            many
        ));
        assert!(fetch_due(
            stamp(1, 1_000),
            2,
            true,
            60_000,
            false,
            Some(5_000),
            many
        ));
    }

    #[test]
    fn spec014_vital_values_use_their_unit_and_the_locale() {
        assert_eq!(format_vital(Locale::Es, Vital::Lcp, 4208.0), "4,2 s");
        assert_eq!(format_vital(Locale::En, Vital::Lcp, 4208.0), "4.2 s");
        assert_eq!(format_vital(Locale::En, Vital::Ttfb, 3.3), "3 ms");
        assert_eq!(format_vital(Locale::Es, Vital::Cls, 0.0), "0,00");
        assert_eq!(format_vital(Locale::En, Vital::Cls, 0.256), "0.26");
        assert_eq!(thresholds_hint(Locale::Es, Vital::Lcp), "≤ 2,5 s · > 4,0 s");
        assert_eq!(
            thresholds_hint(Locale::En, Vital::Inp),
            "≤ 200 ms · > 500 ms"
        );
        assert_eq!(thresholds_hint(Locale::En, Vital::Cls), "≤ 0.10 · > 0.25");
    }

    fn insights_result() -> Value {
        json!({
            "lab": true, "findingsTotal": 15, "traced": false,
            "findings": (0..13).map(|i| if i == 0 {
                json!({"id": "lcpBreakdown:0123456789ab", "rule": "lcpBreakdown", "metric": "lcp",
                       "element": {"ref": "r5", "role": "img", "name": "Hero", "selector": "img.hero"},
                       "evidence": {"lcpMs": 2610.0, "natural": [3000, 2000], "share": 0.6912,
                                    "url": "https://shop.test/hero.jpg"},
                       "estimatedSavingsMs": 1200.0, "hint": "Serve a smaller image."})
            } else {
                json!({"id": format!("cacheHeaders:{i}"), "rule": "cacheHeaders", "metric": "repeatVisit",
                       "evidence": {"maxAge": 60}, "estimatedSavingsBytes": 2048, "hint": "Cache it."})
            }).collect::<Vec<_>>(),
            "attribution": {
                "lcp": {"available": true, "lcpMs": 2610.0, "element": {"ref": "r5", "role": "img", "name": "Hero"},
                        "phases": {"ttfbMs": 300.0, "loadDelayMs": 110.0, "loadTimeMs": 1800.0, "renderDelayMs": 400.0},
                        "dominantPhase": "loadTime"},
                "cls": {"available": true, "value": 0.21, "shiftCount": 2,
                        "elements": [{"element": {"selector": "div.promo"}, "score": 0.21, "shifts": 2}]},
                "inp": {"available": false, "reason": "no interaction"}
            }
        })
    }

    #[test]
    fn s051_insights_summary_rows_attribution_and_overflow() {
        let s = insights_summary(&insights_result());
        assert_eq!(s.findings.len(), MAX_INSIGHT_ROWS);
        assert_eq!(s.more, 15 - MAX_INSIGHT_ROWS);
        let first = &s.findings[0];
        assert_eq!(first.rule, "lcpBreakdown");
        // The selector names the element; the session ref never does.
        assert_eq!(first.element.as_deref(), Some("img.hero"));
        assert_eq!(
            first.evidence,
            "lcpMs 2610 \u{b7} natural 3000\u{d7}2000 \u{b7} share 0.691 \u{b7} url https://shop.test/hero.jpg"
        );
        assert_eq!(first.savings_ms, Some(1200.0));
        assert_eq!(first.savings_bytes, None);
        // The hint is translated by rule (and LCP phase), not taken from the engine text.
        assert_eq!(first.hint_key, Some(Key::HintLcpRenderDelay));
        assert!(hint_text(Locale::Es, first).starts_with("El elemento del LCP se pinta tarde"));
        assert_eq!(
            hint_text(Locale::En, first),
            InsightHint::LcpRenderDelay.en()
        );
        assert_eq!(s.findings[1].hint_key, Some(Key::HintCacheHeaders));
        assert!(hint_text(Locale::Es, &s.findings[1]).starts_with("Este archivo estático"));
        let lcp = &s.attribution[0];
        assert_eq!(lcp.value, Ok(2610.0));
        assert_eq!(lcp.element.as_deref(), Some("img \u{201c}Hero\u{201d}"));
        assert_eq!(lcp.phases.len(), 4);
        assert_eq!(lcp.dominant, Some(Phase::LoadTime));
        let cls = &s.attribution[1];
        assert_eq!(cls.value, Ok(0.21));
        assert_eq!(cls.element.as_deref(), Some("div.promo"));
        assert_eq!(cls.shifts, Some(2));
        assert_eq!(s.attribution[2].value, Err("no interaction".to_owned()));
        assert!(!s.traced);
    }

    #[test]
    fn s051_insights_summary_never_invents_values() {
        let s = insights_summary(&json!({}));
        assert!(s.findings.is_empty());
        assert_eq!(s.more, 0);
        assert!(s.attribution.iter().all(|a| a.value.is_err()));
        let inp = insights_summary(
            &json!({"attribution": {"inp": {"available": true, "valueMs": 320.0,
            "event": "click", "target": {"role": "button", "name": "Pay"},
            "inputDelayMs": 20.0, "processingMs": 260.0, "presentationMs": 40.0,
            "dominantPhase": "processing"}}}),
        );
        let inp = &inp.attribution[2];
        assert_eq!(inp.value, Ok(320.0));
        assert_eq!(inp.event.as_deref(), Some("click"));
        assert_eq!(inp.dominant, Some(Phase::Processing));
        assert_eq!(
            inp.phases,
            vec![
                (Phase::InputDelay, 20.0),
                (Phase::Processing, 260.0),
                (Phase::Presentation, 40.0)
            ]
        );
    }

    #[test]
    fn s051_insights_read_follows_each_metrics_read() {
        let at = |at_ms| FetchStamp {
            navigation_id: 1,
            at_ms,
        };
        assert!(!insights_due(None, None));
        assert!(insights_due(Some(at(10)), None));
        assert!(insights_due(Some(at(20)), Some(at(10))));
        assert!(!insights_due(Some(at(10)), Some(at(10))));
        assert_eq!(ObserveKind::Insights.task_name(), "ui.insights");
    }

    #[test]
    fn s051_savings_shares_and_evidence_cut() {
        let row = InsightRow {
            savings_ms: Some(1200.0),
            savings_bytes: Some(412_000),
            ..Default::default()
        };
        assert_eq!(
            savings_text(Locale::Es, &row).unwrap(),
            "1,2 s \u{b7} 412,0 kB"
        );
        assert_eq!(savings_text(Locale::En, &InsightRow::default()), None);
        let shares = phase_shares(&[(Phase::Ttfb, 100.0), (Phase::LoadTime, 300.0)]);
        assert_eq!(shares, vec![(Phase::Ttfb, 0.25), (Phase::LoadTime, 0.75)]);
        assert!(phase_shares(&[(Phase::Ttfb, 0.0)]).is_empty());
        let long = evidence_summary(&json!({"url": "x".repeat(400)}));
        assert_eq!(long.chars().count(), EVIDENCE_CHARS);
        assert!(long.ends_with('\u{2026}'));
        assert_eq!(element_label(&json!({"ref": "r1"})), None);
    }
}

#[cfg(test)]
mod hint_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn s051_hints_follow_the_lcp_phase_and_unknown_rules_keep_the_engine_text() {
        let row = |rule: &str, phase: &str| {
            insights_summary(&json!({"findings": [{"rule": rule, "hint": "engine text",
                "evidence": {"dominantPhase": phase}}]}))
            .findings
            .remove(0)
        };
        assert_eq!(
            row("lcpBreakdown", "loadTime").hint_key,
            Some(Key::HintLcpLoadTime)
        );
        assert_eq!(row("lcpBreakdown", "ttfb").hint_key, Some(Key::HintLcpTtfb));
        let unknown = row("futureRule", "");
        assert_eq!(unknown.hint_key, None);
        assert_eq!(hint_text(Locale::Es, &unknown), "engine text");
        for hint in InsightHint::ALL {
            assert_ne!(tr(Locale::Es, hint_key(hint)), hint.en(), "{hint:?}");
            assert_eq!(tr(Locale::En, hint_key(hint)), hint.en(), "{hint:?}");
        }
    }
}
