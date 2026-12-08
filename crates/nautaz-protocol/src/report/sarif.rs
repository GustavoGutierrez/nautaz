//! Spec 044-C: SARIF 2.1.0 log of the accessibility/layout findings of a report.
//!
//! A minimal valid subset of OASIS SARIF 2.1.0: one run, the tool driver with the local
//! rule inventory as `rules`, one `result` per finding. The status maps to `kind`
//! (`fail`, `review`, `notApplicable`, `pass`); only `fail` carries a `level` other than
//! `none` (the specification requires `none` for every other kind). The element is a
//! logical location (the finding's locator), never page HTML. `partialFingerprints`
//! carries the finding's stable fingerprint so code-scanning tools can follow it.

use super::super::*;
use serde_json::{Value, json};

pub const SARIF_VERSION: &str = "2.1.0";
pub const SARIF_SCHEMA_URI: &str = "https://json.schemastore.org/sarif-2.1.0.json";
pub const SARIF_FILE_NAME: &str = "report.sarif";
pub const SARIF_FINGERPRINT_KEY: &str = "nautazFindingFingerprint/v1";

fn sarif_kind(status: &str) -> &'static str {
    match status {
        "fail" => "fail",
        "review" => "review",
        "pass" => "pass",
        _ => "notApplicable",
    }
}

/// The SARIF log of a (selected, redacted) report view.
pub fn sarif_report(report: &Value) -> Value {
    let findings: Vec<&Value> = report["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let mut rule_ids: Vec<String> = AUDIT_RULES.iter().map(|r| r.id.to_string()).collect();
    for f in &findings {
        let id = f["ruleId"].as_str().unwrap_or("").to_string();
        if !id.is_empty() && !rule_ids.contains(&id) {
            rule_ids.push(id);
        }
    }
    let rules: Vec<Value> = rule_ids
        .iter()
        .map(|id| {
            let rule = AUDIT_RULES.iter().find(|r| r.id == id);
            let wcag = wcag_metadata(rule.map_or("", |r| r.wcag));
            let mut out = json!({
                "id": id,
                "shortDescription": {"text": rule.map_or(id.as_str(), |r| r.checks)},
                "defaultConfiguration": {"level": sarif_level(rule.map_or("info", |r| r.severity))},
                "properties": {"tags": wcag["tags"]},
            });
            if let Some(url) = wcag["helpUrl"].as_str() {
                out["helpUri"] = json!(url);
            }
            out
        })
        .collect();
    let results: Vec<Value> = findings
        .iter()
        .map(|f| {
            let rule_id = f["ruleId"].as_str().unwrap_or("");
            let status = f["status"].as_str().unwrap_or("");
            let kind = sarif_kind(status);
            let level = if kind == "fail" {
                sarif_level(f["impact"].as_str().unwrap_or("info"))
            } else {
                "none"
            };
            let target: Vec<String> = f["nodes"][0]["target"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().map(str::to_string))
                .collect();
            let mut message = f["summary"].as_str().unwrap_or(rule_id).to_string();
            if let Some(reason) = f["nodes"][0]["failureSummary"]
                .as_str()
                .filter(|r| !r.is_empty())
            {
                message.push_str(": ");
                message.push_str(reason);
            }
            let mut result = json!({
                "ruleId": rule_id,
                "ruleIndex": rule_ids.iter().position(|r| r == rule_id).unwrap_or(0),
                "kind": kind,
                "level": level,
                "message": {"text": message},
                "locations": [{
                    "logicalLocations": [{
                        "fullyQualifiedName": target.join(" >>> "),
                        "kind": "element",
                    }]
                }],
                "properties": {
                    "nautazStatus": status,
                    "impact": f["impact"],
                    "findingId": f["findingId"],
                    "spaceId": f["spaceId"],
                    "viewport": f["viewport"],
                    "seq": f["seq"],
                },
            });
            if let Some(fp) = f["fingerprint"].as_str().filter(|s| !s.is_empty()) {
                result["partialFingerprints"] = json!({SARIF_FINGERPRINT_KEY: fp});
            }
            result
        })
        .collect();
    let env = &report["environment"];
    let mut driver = json!({
        "name": "Nautaz Browser",
        "informationUri": "https://nautaz.dev",
        "rules": rules,
    });
    if let Some(version) = env["product"]["version"].as_str() {
        driver["version"] = json!(version);
    }
    json!({
        "$schema": SARIF_SCHEMA_URI,
        "version": SARIF_VERSION,
        "runs": [{
            "tool": {"driver": driver},
            "automationDetails": {"id": format!("nautaz/audit/{}", report["runId"].as_str().unwrap_or("unknown"))},
            "results": results,
            "properties": {
                "nautazReportSchema": REPORT_SCHEMA,
                "disclaimer": "Automated checks only; a clean result is not a conformance claim (WCAG-EM).",
            },
        }]
    })
}

/// Structural checks of the subset we write (the E2E also validates against the official
/// JSON schema when it is available offline).
pub fn validate_sarif(doc: &Value) -> Result<(), String> {
    if doc["version"] != SARIF_VERSION {
        return Err("version must be 2.1.0".into());
    }
    let runs = doc["runs"].as_array().ok_or("runs must be an array")?;
    for (i, run) in runs.iter().enumerate() {
        let driver = &run["tool"]["driver"];
        if !driver["name"].is_string() {
            return Err(format!("runs[{i}].tool.driver.name is required"));
        }
        let rules = driver["rules"].as_array().cloned().unwrap_or_default();
        let mut seen = std::collections::BTreeSet::new();
        for rule in &rules {
            let id = rule["id"].as_str().ok_or("rule.id is required")?;
            if !seen.insert(id.to_string()) {
                return Err(format!("duplicate rule id {id}"));
            }
        }
        for (j, result) in run["results"].as_array().into_iter().flatten().enumerate() {
            let at = format!("runs[{i}].results[{j}]");
            if !result["message"]["text"].is_string() {
                return Err(format!("{at}.message.text is required"));
            }
            let kind = result["kind"].as_str().unwrap_or("fail");
            if ![
                "pass",
                "open",
                "informational",
                "notApplicable",
                "review",
                "fail",
            ]
            .contains(&kind)
            {
                return Err(format!("{at}.kind {kind} is not a SARIF kind"));
            }
            let level = result["level"].as_str().unwrap_or("warning");
            if !["none", "note", "warning", "error"].contains(&level) {
                return Err(format!("{at}.level {level} is not a SARIF level"));
            }
            if kind != "fail" && level != "none" {
                return Err(format!("{at}: a {kind} result must have level none"));
            }
            if let Some(index) = result["ruleIndex"].as_u64() {
                let rule = rules
                    .get(index as usize)
                    .ok_or(format!("{at}.ruleIndex out of range"))?;
                if rule["id"] != result["ruleId"] {
                    return Err(format!("{at}.ruleIndex does not point at ruleId"));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::*;

    #[test]
    fn e06_sarif_from_findings_is_valid_and_maps_status_to_kind() {
        let mut report = build_report(&inputs());
        apply_report_profile(&mut report, ReportProfile::Share);
        let sarif = sarif_report(&report);
        validate_sarif(&sarif).unwrap();
        assert_eq!(sarif["version"], "2.1.0");
        let results = sarif["runs"][0]["results"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        let fail = results.iter().find(|r| r["ruleId"] == "img.alt").unwrap();
        assert_eq!(fail["kind"], "fail");
        assert_eq!(fail["level"], "error");
        assert_eq!(fail["partialFingerprints"][SARIF_FINGERPRINT_KEY], "aa");
        assert_eq!(
            fail["locations"][0]["logicalLocations"][0]["fullyQualifiedName"],
            "iframe#a >>> img.hero"
        );
        let review = results
            .iter()
            .find(|r| r["ruleId"] == "contrast.text")
            .unwrap();
        assert_eq!(review["kind"], "review");
        assert_eq!(review["level"], "none");
        // ruleIndex points into the driver's rules (the inventory first).
        let rules = sarif["runs"][0]["tool"]["driver"]["rules"]
            .as_array()
            .unwrap();
        assert_eq!(rules.len(), AUDIT_RULES.len());
        assert_eq!(
            rules[fail["ruleIndex"].as_u64().unwrap() as usize]["id"],
            "img.alt"
        );
        assert_eq!(sarif, sarif_report(&report));
    }

    #[test]
    fn e06_sarif_validator_rejects_what_the_spec_forbids() {
        let mut report = build_report(&inputs());
        apply_report_profile(&mut report, ReportProfile::Share);
        let good = sarif_report(&report);
        let mut bad = good.clone();
        bad["runs"][0]["results"][1]["level"] = json!("error");
        assert!(validate_sarif(&bad).unwrap_err().contains("level none"));
        let mut bad = good.clone();
        bad["version"] = json!("2.0.0");
        assert!(validate_sarif(&bad).is_err());
        let mut bad = good;
        bad["runs"][0]["results"][0]["ruleIndex"] = json!(99);
        assert!(validate_sarif(&bad).is_err());
        // No findings: still a valid log with an empty result list.
        let empty = sarif_report(&json!({"runId": "x", "findings": []}));
        validate_sarif(&empty).unwrap();
        assert_eq!(empty["runs"][0]["results"], json!([]));
    }
}
