//! Spec 014: Core Web Vitals classification of the lab `metrics` result (F33).
//!
//! Thresholds are the published web.dev ones ("good" up to the first bound inclusive,
//! "poor" above the second). They classify lab values measured in this session; they are
//! not field data (CrUX, 75th percentile of 28 days). A metric the engine did not report,
//! or reported as invalid, has no rating and keeps the engine's reason: never a 0.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Vital {
    Lcp,
    Cls,
    Inp,
    Fcp,
    Ttfb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rating {
    Good,
    NeedsImprovement,
    Poor,
}

impl Rating {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::NeedsImprovement => "needs-improvement",
            Self::Poor => "poor",
        }
    }
}

impl Vital {
    /// Display order of the inspector: the three Core Web Vitals, then the diagnostics.
    pub const ALL: [Vital; 5] = [Vital::Lcp, Vital::Cls, Vital::Inp, Vital::Fcp, Vital::Ttfb];

    /// Name of the metric in the `metrics` result.
    pub fn metric_name(self) -> &'static str {
        match self {
            Self::Lcp => "lcp",
            Self::Cls => "cls",
            Self::Inp => "inp",
            Self::Fcp => "fcp",
            Self::Ttfb => "ttfb",
        }
    }

    /// (good up to, poor above), in the engine unit: milliseconds, or the CLS score.
    pub fn thresholds(self) -> (f64, f64) {
        match self {
            Self::Lcp => (2500.0, 4000.0),
            Self::Cls => (0.1, 0.25),
            Self::Inp => (200.0, 500.0),
            Self::Fcp => (1800.0, 3000.0),
            Self::Ttfb => (800.0, 1800.0),
        }
    }

    /// `true` for LCP, CLS and INP (the Core Web Vitals proper).
    pub fn is_core(self) -> bool {
        matches!(self, Self::Lcp | Self::Cls | Self::Inp)
    }
}

/// web.dev rating of `value` (engine unit). `None` for a negative or non-finite value.
pub fn rate(vital: Vital, value: f64) -> Option<Rating> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let (good, poor) = vital.thresholds();
    Some(if value <= good {
        Rating::Good
    } else if value <= poor {
        Rating::NeedsImprovement
    } else {
        Rating::Poor
    })
}

/// One vital read from a `metrics` result.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VitalReading {
    pub vital: Vital,
    pub value: Option<f64>,
    pub rating: Option<Rating>,
    /// Why there is no value (engine `reason`, or "not reported").
    pub reason: Option<String>,
    pub source: Option<String>,
}

/// The five vitals of a `metrics` result (`{"metrics":[{name,available,valid,value,..}]}`),
/// in [`Vital::ALL`] order.
pub fn vitals_from_metrics(result: &Value) -> Vec<VitalReading> {
    let metrics = result["metrics"].as_array();
    Vital::ALL
        .iter()
        .map(|&vital| {
            let entry = metrics.and_then(|items| {
                items
                    .iter()
                    .find(|m| m["name"].as_str() == Some(vital.metric_name()))
            });
            let Some(entry) = entry else {
                return VitalReading {
                    vital,
                    value: None,
                    rating: None,
                    reason: Some("not reported".into()),
                    source: None,
                };
            };
            let source = entry["source"].as_str().map(str::to_owned);
            let engine_reason = entry["reason"].as_str().map(str::to_owned);
            let usable = entry["available"].as_bool() == Some(true)
                && entry["valid"].as_bool() != Some(false);
            let value = entry["value"]
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.0);
            match (usable, value) {
                (true, Some(value)) => VitalReading {
                    vital,
                    value: Some(value),
                    rating: rate(vital, value),
                    reason: None,
                    source,
                },
                (true, None) => VitalReading {
                    vital,
                    value: None,
                    rating: None,
                    reason: engine_reason.or(Some("invalid value".into())),
                    source,
                },
                (false, _) => VitalReading {
                    vital,
                    value: None,
                    rating: None,
                    reason: engine_reason.or(Some("not available".into())),
                    source,
                },
            }
        })
        .collect()
}

/// CrUX metric name of a vital (`record.metrics` keys).
pub fn crux_metric_name(vital: Vital) -> &'static str {
    match vital {
        Vital::Lcp => "largest_contentful_paint",
        Vital::Cls => "cumulative_layout_shift",
        Vital::Inp => "interaction_to_next_paint",
        Vital::Fcp => "first_contentful_paint",
        Vital::Ttfb => "experimental_time_to_first_byte",
    }
}

/// The five vitals of a normalized `crux` result (field data: 75th percentile over the
/// collection period). A metric CrUX does not have stays without value: "no field data".
pub fn vitals_from_crux(result: &Value) -> Vec<VitalReading> {
    let metrics = &result["record"]["metrics"];
    Vital::ALL
        .iter()
        .map(|&vital| {
            let p75 = &metrics[crux_metric_name(vital)]["percentiles"]["p75"];
            // CrUX sends CLS percentiles as strings ("0.05").
            let value = p75
                .as_f64()
                .or_else(|| p75.as_str().and_then(|s| s.parse::<f64>().ok()))
                .filter(|v| v.is_finite() && *v >= 0.0);
            VitalReading {
                vital,
                value,
                rating: value.and_then(|v| rate(vital, v)),
                reason: value.is_none().then(|| "no field data".to_owned()),
                source: Some("crux-p75".to_owned()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn spec014_vitals_thresholds_match_web_dev() {
        assert_eq!(Vital::Lcp.thresholds(), (2500.0, 4000.0));
        assert_eq!(Vital::Cls.thresholds(), (0.1, 0.25));
        assert_eq!(Vital::Inp.thresholds(), (200.0, 500.0));
        assert_eq!(Vital::Fcp.thresholds(), (1800.0, 3000.0));
        assert_eq!(Vital::Ttfb.thresholds(), (800.0, 1800.0));
        assert!(Vital::Lcp.is_core() && Vital::Cls.is_core() && Vital::Inp.is_core());
        assert!(!Vital::Fcp.is_core() && !Vital::Ttfb.is_core());
    }

    #[test]
    fn spec014_vitals_thresholds_boundaries_are_inclusive_for_good() {
        use Rating::*;
        let cases = [
            (Vital::Lcp, 0.0, Good),
            (Vital::Lcp, 2500.0, Good),
            (Vital::Lcp, 2500.1, NeedsImprovement),
            (Vital::Lcp, 4000.0, NeedsImprovement),
            (Vital::Lcp, 4000.1, Poor),
            (Vital::Cls, 0.1, Good),
            (Vital::Cls, 0.1001, NeedsImprovement),
            (Vital::Cls, 0.25, NeedsImprovement),
            (Vital::Cls, 0.26, Poor),
            (Vital::Inp, 200.0, Good),
            (Vital::Inp, 201.0, NeedsImprovement),
            (Vital::Inp, 500.0, NeedsImprovement),
            (Vital::Inp, 501.0, Poor),
            (Vital::Fcp, 1800.0, Good),
            (Vital::Fcp, 3000.0, NeedsImprovement),
            (Vital::Fcp, 3001.0, Poor),
            (Vital::Ttfb, 800.0, Good),
            (Vital::Ttfb, 1800.0, NeedsImprovement),
            (Vital::Ttfb, 1800.5, Poor),
        ];
        for (vital, value, expected) in cases {
            assert_eq!(rate(vital, value), Some(expected), "{vital:?} {value}");
        }
        assert_eq!(rate(Vital::Lcp, -1.0), None);
        assert_eq!(rate(Vital::Cls, f64::NAN), None);
        assert_eq!(rate(Vital::Inp, f64::INFINITY), None);
        assert_eq!(Rating::NeedsImprovement.as_str(), "needs-improvement");
    }

    #[test]
    fn spec014_vitals_read_a_real_metrics_result_without_inventing_values() {
        // Shape of a real F33 result (fixture page, no interaction yet).
        let result = json!({"lab": true, "fieldData": false, "metrics": [
            {"available": true, "name": "ttfb", "source": "navigation-timing", "unit": "ms", "valid": true, "value": 3.3},
            {"available": true, "name": "fcp", "source": "paint-timing", "unit": "ms", "valid": true, "value": 3208.0},
            {"available": true, "name": "lcp", "source": "performance-observer", "unit": "ms", "valid": true, "value": 4208.0},
            {"available": true, "name": "cls", "source": "performance-observer", "unit": "score", "valid": true, "value": 0.0},
            {"available": false, "name": "inp", "reason": "no interaction", "source": "event-timing", "unit": "ms", "valid": false, "value": null}
        ]});
        let vitals = vitals_from_metrics(&result);
        assert_eq!(
            vitals.iter().map(|v| v.vital).collect::<Vec<_>>(),
            Vital::ALL.to_vec()
        );
        let lcp = &vitals[0];
        assert_eq!(lcp.value, Some(4208.0));
        assert_eq!(lcp.rating, Some(Rating::Poor));
        assert_eq!(lcp.source.as_deref(), Some("performance-observer"));
        // CLS 0 is a real measurement: rated good, not "missing".
        assert_eq!(vitals[1].value, Some(0.0));
        assert_eq!(vitals[1].rating, Some(Rating::Good));
        let inp = &vitals[2];
        assert_eq!(inp.value, None);
        assert_eq!(inp.rating, None);
        assert_eq!(inp.reason.as_deref(), Some("no interaction"));
        assert_eq!(vitals[3].rating, Some(Rating::Poor));
        assert_eq!(vitals[4].rating, Some(Rating::Good));
    }

    #[test]
    fn spec014_vitals_missing_or_invalid_metrics_keep_a_reason() {
        let result = json!({"metrics": [
            {"available": true, "name": "lcp", "valid": false, "value": 12.0, "reason": "observer not supported"},
            {"available": true, "name": "cls", "valid": true, "value": "x"}
        ]});
        let vitals = vitals_from_metrics(&result);
        assert_eq!(vitals[0].value, None);
        assert_eq!(vitals[0].reason.as_deref(), Some("observer not supported"));
        assert_eq!(vitals[1].value, None);
        assert_eq!(vitals[1].reason.as_deref(), Some("invalid value"));
        // Not in the result at all.
        assert_eq!(vitals[2].reason.as_deref(), Some("not reported"));
        assert!(vitals.iter().all(|v| v.rating.is_none()));
        assert_eq!(vitals_from_metrics(&json!({})).len(), 5);
    }

    #[test]
    fn spec014_vitals_read_crux_p75_as_field_data() {
        assert_eq!(crux_metric_name(Vital::Lcp), "largest_contentful_paint");
        assert_eq!(
            crux_metric_name(Vital::Ttfb),
            "experimental_time_to_first_byte"
        );
        let result = json!({"fieldData": true, "source": "crux", "record": {"metrics": {
            "largest_contentful_paint": {"percentiles": {"p75": 2600}},
            "cumulative_layout_shift": {"percentiles": {"p75": "0.05"}},
            "interaction_to_next_paint": {"percentiles": {"p75": 640}},
            "first_contentful_paint": {"percentiles": {"p75": 1200.0}}
        }}});
        let vitals = vitals_from_crux(&result);
        assert_eq!(vitals.len(), 5);
        assert_eq!(vitals[0].value, Some(2600.0));
        assert_eq!(vitals[0].rating, Some(Rating::NeedsImprovement));
        assert_eq!(vitals[1].value, Some(0.05));
        assert_eq!(vitals[1].rating, Some(Rating::Good));
        assert_eq!(vitals[2].rating, Some(Rating::Poor));
        assert_eq!(vitals[3].rating, Some(Rating::Good));
        assert_eq!(vitals[4].value, None);
        assert_eq!(vitals[4].reason.as_deref(), Some("no field data"));
        assert!(vitals.iter().all(|v| v.source.as_deref() != Some("lab")));
        assert_eq!(vitals[0].source.as_deref(), Some("crux-p75"));
    }
}
