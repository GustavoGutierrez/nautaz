//! Spec 044-A: the one status/severity contract of the report and its mappings to other
//! formats. Every vocabulary and mapping lives here so it can change in one place.
//!
//! | Nautaz status | CTRF `status` | meaning |
//! |---|---|---|
//! | `pass` | `passed` | checked and met |
//! | `fail` | `failed` | checked and not met |
//! | `review` | `other` | applies but needs a person (WCAG-EM) |
//! | `unsupported` | `skipped` | could not be evaluated |
//! | `skipped` | `skipped` | not run |
//!
//! Severities follow axe-core's impact scale plus `info`. Documented for later exports
//! (044-B/C): SARIF level `critical|serious → error`, `moderate → warning`,
//! `minor → note`, `info → none`; Allure severity `critical → blocker`,
//! `serious → critical`, `moderate → normal`, `minor → minor`, `info → trivial`.

use serde_json::{Value, json};

pub const REPORT_STATUSES: [&str; 5] = ["pass", "fail", "review", "unsupported", "skipped"];
pub const REPORT_SEVERITIES: [&str; 5] = ["critical", "serious", "moderate", "minor", "info"];
/// Row types of the report (the `type` filter).
pub const REPORT_ROW_TYPES: [&str; 6] = [
    "step",
    "assertion",
    "finding",
    "console",
    "network",
    "event",
];
/// WCAG version the accessibility findings refer to.
pub const REPORT_WCAG_VERSION: &str = "2.2";

/// CTRF 0.3.0 `status` of a Nautaz status (`rawStatus` keeps ours).
pub fn ctrf_status(status: &str) -> &'static str {
    match status {
        "pass" => "passed",
        "fail" => "failed",
        "review" => "other",
        "unsupported" | "skipped" => "skipped",
        _ => "other",
    }
}

/// SARIF `level` of a failed result (spec 044-C `report.sarif`; other kinds use `none`).
pub fn sarif_level(severity: &str) -> &'static str {
    match severity {
        "critical" | "serious" => "error",
        "moderate" => "warning",
        "minor" => "note",
        _ => "none",
    }
}

/// Allure severity (documented mapping; not exported yet).
pub fn allure_severity(severity: &str) -> &'static str {
    match severity {
        "critical" => "blocker",
        "serious" => "critical",
        "moderate" => "normal",
        "minor" => "minor",
        _ => "trivial",
    }
}

/// Status of a recorded command: `pass` when it succeeded, `skipped` when it was
/// cancelled before it ran to completion, `fail` otherwise.
pub fn command_status(ok: Option<bool>, code: Option<&str>) -> &'static str {
    match (ok, code) {
        (Some(true), _) => "pass",
        (_, Some("CANCELLED" | "PLAN_CANCELLED")) => "skipped",
        _ => "fail",
    }
}

/// Status of a 043 audit finding (already `pass|fail|review|unsupported`).
pub fn finding_status(status: &str) -> &'static str {
    match status {
        "pass" => "pass",
        "fail" => "fail",
        "review" => "review",
        _ => "unsupported",
    }
}

/// Severity on the report scale. The 043 audit already uses axe-core's impact names;
/// anything else is `info`.
pub fn report_severity(severity: &str) -> &'static str {
    match severity {
        "critical" => "critical",
        "serious" => "serious",
        "moderate" => "moderate",
        "minor" => "minor",
        _ => "info",
    }
}

/// Severity of a non-finding row for the severity filter: a failure is `serious`, the
/// rest `info` (findings carry their own).
pub fn row_severity(status: &str) -> &'static str {
    if status == "fail" { "serious" } else { "info" }
}

/// Rank for stable ordering (most severe first).
pub fn severity_rank(severity: &str) -> usize {
    REPORT_SEVERITIES
        .iter()
        .position(|s| *s == severity)
        .unwrap_or(REPORT_SEVERITIES.len())
}

/// WCAG success criterion: (id, level, Understanding slug).
const WCAG_CRITERIA: [(&str, &str, &str); 6] = [
    ("1.1.1", "a", "non-text-content"),
    ("1.3.1", "a", "info-and-relationships"),
    ("1.4.3", "aa", "contrast-minimum"),
    ("1.4.10", "aa", "reflow"),
    ("3.3.2", "a", "labels-or-instructions"),
    ("4.1.2", "a", "name-role-value"),
];

/// axe-core-style accessibility metadata of a rule's `wcag` field (`"1.3.1, 4.1.2"`):
/// success criteria, tags (`wcag2a`, `wcag2aa`, `wcag131`…) and the W3C Understanding
/// page of the first criterion (shown as text, never as an active link).
pub fn wcag_metadata(wcag: &str) -> Value {
    let mut criteria = Vec::new();
    let mut tags: Vec<String> = Vec::new();
    let mut help_url = Value::Null;
    for sc in wcag.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        criteria.push(sc.to_string());
        if let Some((_, level, slug)) = WCAG_CRITERIA.iter().find(|(id, _, _)| *id == sc) {
            let level_tag = format!("wcag2{level}");
            if !tags.contains(&level_tag) {
                tags.push(level_tag);
            }
            if help_url.is_null() {
                help_url = json!(format!(
                    "https://www.w3.org/WAI/WCAG22/Understanding/{slug}.html"
                ));
            }
        }
        tags.push(format!("wcag{}", sc.replace('.', "")));
    }
    tags.sort();
    tags.dedup();
    json!({
        "wcagVersion": REPORT_WCAG_VERSION,
        "successCriteria": criteria,
        "tags": tags,
        "helpUrl": help_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e01_status_contract_maps_to_ctrf() {
        let table = [
            ("pass", "passed"),
            ("fail", "failed"),
            ("review", "other"),
            ("unsupported", "skipped"),
            ("skipped", "skipped"),
        ];
        for (ours, ctrf) in table {
            assert!(REPORT_STATUSES.contains(&ours));
            assert_eq!(ctrf_status(ours), ctrf);
        }
        assert_eq!(command_status(Some(true), Some("OK")), "pass");
        assert_eq!(command_status(Some(false), Some("CANCELLED")), "skipped");
        assert_eq!(command_status(Some(false), Some("EXPECT_FAILED")), "fail");
        assert_eq!(finding_status("weird"), "unsupported");
    }

    #[test]
    fn e01_severity_scale_and_documented_mappings() {
        let table = [
            ("critical", "error", "blocker"),
            ("serious", "error", "critical"),
            ("moderate", "warning", "normal"),
            ("minor", "note", "minor"),
            ("info", "none", "trivial"),
        ];
        for (i, (sev, sarif, allure)) in table.iter().enumerate() {
            assert_eq!(REPORT_SEVERITIES[i], *sev);
            assert_eq!(sarif_level(sev), *sarif);
            assert_eq!(allure_severity(sev), *allure);
            assert_eq!(severity_rank(sev), i);
        }
        // The 043 audit already speaks axe-core impacts.
        for rule in crate::AUDIT_RULES {
            assert_eq!(report_severity(rule.severity), rule.severity);
        }
        assert_eq!(report_severity("high"), "info");
    }

    #[test]
    fn e01_wcag_metadata_like_axe_tags() {
        let meta = wcag_metadata("1.3.1, 3.3.2, 4.1.2");
        assert_eq!(meta["wcagVersion"], "2.2");
        assert_eq!(meta["successCriteria"], json!(["1.3.1", "3.3.2", "4.1.2"]));
        assert_eq!(
            meta["tags"],
            json!(["wcag131", "wcag2a", "wcag332", "wcag412"])
        );
        assert_eq!(
            meta["helpUrl"],
            "https://www.w3.org/WAI/WCAG22/Understanding/info-and-relationships.html"
        );
        assert_eq!(
            wcag_metadata("1.4.3")["tags"],
            json!(["wcag143", "wcag2aa"])
        );
        for rule in crate::AUDIT_RULES {
            assert!(
                !wcag_metadata(rule.wcag)["helpUrl"].is_null(),
                "{}",
                rule.id
            );
        }
    }
}
