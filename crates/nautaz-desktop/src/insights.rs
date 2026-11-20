//! Spec 014: pure model of the inspector's SEO and Rendimiento tabs (no egui, no engine).
//!
//! The data are the engine's own results: `meta` (SEO sections and heuristic issues) and
//! `metrics` (F33 lab metrics) or `crux` (F34 field data). Nothing here invents a value:
//! a field the result does not carry stays `None` and the view says so. Page strings
//! (titles, descriptions, headings, JSON-LD types) are untrusted and only shown as text.

use crate::i18n::Locale;
use nautaz_protocol::{Vital, VitalReading, vitals_from_metrics};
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
}
