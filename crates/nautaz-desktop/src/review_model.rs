//! Spec 043: pure model of the inspector's «Accesibilidad» and «Comparar» tabs and of the
//! review simulations (no egui, no engine). Everything here is derived from the engine's
//! own `audit`, `canopy compare` and `emulation` results; nothing is invented.

use nautaz_protocol::{
    CanopyQuery, Command, CommandError, EmulationState, SIMULATIONS, SimulationKind,
    simulation_value, style_check,
};
use serde_json::{Map, Value, json};

/// Status chips of the findings list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusFilter {
    #[default]
    All,
    Fail,
    Review,
    Unsupported,
    Pass,
}

impl StatusFilter {
    pub const ALL: [StatusFilter; 5] = [
        StatusFilter::All,
        StatusFilter::Fail,
        StatusFilter::Review,
        StatusFilter::Unsupported,
        StatusFilter::Pass,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            StatusFilter::All => "all",
            StatusFilter::Fail => "fail",
            StatusFilter::Review => "review",
            StatusFilter::Unsupported => "unsupported",
            StatusFilter::Pass => "pass",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.as_str() == value)
    }
    pub fn accepts(self, status: &str) -> bool {
        self == StatusFilter::All || self.as_str() == status
    }
}

/// One finding as the list shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AuditRow {
    pub finding_id: String,
    pub rule_id: String,
    pub wcag: String,
    pub status: String,
    pub severity: String,
    pub locator: String,
    pub summary: String,
    pub reason: String,
    pub observed: String,
    pub expected: String,
    /// Ephemeral ref of the current navigation (top document only), for the highlight.
    pub reference: Option<String>,
    pub selector: Option<String>,
    /// The typed re-runnable check (`audit` plan step), when the locator allows one.
    pub check: Option<Value>,
}

/// One `audit` result as the tab shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AuditView {
    pub space: String,
    pub viewport: Value,
    pub rules: Vec<String>,
    /// fail, review, unsupported, pass.
    pub counts: [u64; 4],
    pub rows: Vec<AuditRow>,
    pub eligible: u64,
    pub truncated: bool,
    pub scanned: u64,
    pub uncovered: u64,
    pub partial: bool,
    pub notes: Vec<String>,
    pub navigation_id: u64,
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `role "name"`, else the selector or the text, with the frame and shadow context first.
pub fn locator_label(locator: &Value) -> String {
    let mut label = match (
        locator["role"].as_str(),
        locator["name"].as_str(),
        locator["selector"].as_str(),
        locator["text"].as_str(),
    ) {
        (Some(role), Some(name), _, _) => format!("{role} \"{name}\""),
        (Some(role), None, Some(selector), _) => format!("{role} · {selector}"),
        (_, _, Some(selector), _) => selector.to_string(),
        (_, _, _, Some(text)) => format!("\"{text}\""),
        (Some(role), None, None, None) => role.to_string(),
        _ => locator["ref"].as_str().unwrap_or("—").to_string(),
    };
    if let Some(host) = locator["shadowHost"].as_str() {
        label = format!("{host} ›shadow› {label}");
    }
    if let Some(frame) = locator["frame"].as_str() {
        label = format!("{frame} ›› {label}");
    }
    label
}

/// `390×844 · DPR 3 · touch` (the word for touch is the caller's).
pub fn viewport_label(viewport: &Value, touch: &str) -> String {
    let dpr = viewport["dpr"].as_f64().unwrap_or(1.0);
    let dpr = if dpr.fract() == 0.0 {
        format!("{dpr:.0}")
    } else {
        format!("{dpr}")
    };
    let mut label = format!(
        "{}×{} · DPR {dpr}",
        viewport["width"].as_u64().unwrap_or(0),
        viewport["height"].as_u64().unwrap_or(0)
    );
    if viewport["touch"].as_bool() == Some(true) {
        label.push_str(" · ");
        label.push_str(touch);
    }
    label
}

pub fn parse_audit(report: &Value) -> AuditView {
    let summary = &report["summary"];
    let count = |key: &str| summary[key].as_u64().unwrap_or(0);
    let rows = report["findings"]
        .as_array()
        .map(|findings| {
            findings
                .iter()
                .map(|finding| {
                    let rule_id = text(&finding["ruleId"]);
                    let reference = finding["locator"]["ref"]
                        .as_str()
                        .filter(|r| !r.contains(':'))
                        .filter(|_| finding["locator"]["frame"].is_null())
                        .map(str::to_string);
                    AuditRow {
                        finding_id: text(&finding["findingId"]),
                        wcag: nautaz_protocol::audit_rule(&rule_id)
                            .map(|rule| rule.wcag.to_string())
                            .unwrap_or_default(),
                        rule_id,
                        status: text(&finding["status"]),
                        severity: text(&finding["severity"]),
                        locator: locator_label(&finding["locator"]),
                        summary: text(&finding["summary"]),
                        reason: text(&finding["reason"]),
                        observed: compact(&finding["observed"]),
                        expected: compact(&finding["expected"]),
                        reference,
                        selector: finding["locator"]["selector"].as_str().map(str::to_string),
                        check: finding.get("check").filter(|c| !c.is_null()).cloned(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let coverage = &report["coverage"];
    AuditView {
        space: text(&report["space"]),
        viewport: report["viewport"].clone(),
        rules: report["rules"]
            .as_array()
            .map(|rules| rules.iter().map(text).collect())
            .unwrap_or_default(),
        counts: [
            count("fail"),
            count("review"),
            count("unsupported"),
            count("pass"),
        ],
        rows,
        eligible: report["eligible"].as_u64().unwrap_or(0),
        truncated: report["truncated"].as_bool().unwrap_or(false),
        scanned: coverage["scanned"].as_u64().unwrap_or(0),
        uncovered: coverage["frames"]["uncovered"]
            .as_array()
            .map_or(0, |list| list.len() as u64),
        partial: coverage["partial"].as_bool().unwrap_or(false),
        notes: coverage["notes"]
            .as_array()
            .map(|notes| notes.iter().map(text).collect())
            .unwrap_or_default(),
        navigation_id: report["navigationId"].as_u64().unwrap_or(0),
    }
}

/// `{"k": v}` on one line, objects without braces noise; empty for null/{}.
fn compact(value: &Value) -> String {
    match value {
        Value::Object(map) if map.is_empty() => String::new(),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| format!("{k}: {}", text(v)))
            .collect::<Vec<_>>()
            .join(" · "),
        Value::Null => String::new(),
        other => text(other),
    }
}

/// Rows the list shows (indices into `rows`), in report order.
pub fn visible_rows(
    rows: &[AuditRow],
    status: StatusFilter,
    rule: Option<&str>,
    query: &str,
) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    rows.iter()
        .enumerate()
        .filter(|(_, row)| status.accepts(&row.status))
        .filter(|(_, row)| rule.is_none_or(|rule| row.rule_id == rule))
        .filter(|(_, row)| {
            query.is_empty()
                || [&row.summary, &row.locator, &row.rule_id, &row.reason]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&query))
        })
        .map(|(index, _)| index)
        .collect()
}

fn command(method: &str, params: Value) -> Result<Command, CommandError> {
    serde_json::from_value(json!({"method": method, "params": params}))
        .map_err(|error| CommandError::invalid_argument(error.to_string()))
}

/// «Auditar»: every rule, the longest list (passes are counted, not listed).
pub fn audit_command(space: &str) -> Command {
    command(
        "audit",
        json!({"space": space, "limit": nautaz_protocol::MAX_AUDIT_LIMIT}),
    )
    .expect("a valid audit command")
}

/// «Resaltar»: a Canopy highlight on the row's element (its ref in this navigation, else
/// its verified selector). `None` when neither can name it from the top document.
pub fn highlight_command(space: &str, row: &AuditRow) -> Option<Command> {
    let mut params = json!({"space": space, "action": "highlight", "label": row.rule_id});
    if let Some(reference) = &row.reference {
        params["ref"] = json!(reference);
    } else if let Some(selector) = row
        .selector
        .as_ref()
        .filter(|_| !row.locator.contains("››"))
    {
        params["selector"] = json!(selector);
    } else {
        return None;
    }
    command("canopy", params).ok()
}

/// A proposed check (an `audit` or `canopy` plan step) run on its own as a command.
pub fn check_command(space: &str, check: &Value) -> Result<Command, CommandError> {
    let op = check["op"].as_str().unwrap_or_default();
    if !matches!(op, "audit" | "canopy") {
        return Err(CommandError::invalid_argument(format!(
            "checks are audit or canopy steps, not {op:?}"
        )));
    }
    let mut params: Map<String, Value> = check.as_object().cloned().unwrap_or_default();
    params.remove("op");
    params.insert("space".into(), json!(space));
    command(op, Value::Object(params))
}

/// What running a check says.
#[derive(Debug, Clone, PartialEq)]
pub enum CheckOutcome {
    Passes,
    /// `EXPECT_FAILED`: the defect is there (the message says what).
    Fails(String),
    /// Any other error (the element is gone, a lease…): not a verdict on the defect.
    Error {
        code: String,
        message: String,
    },
}

pub fn check_outcome(result: &Result<Value, CommandError>) -> CheckOutcome {
    match result {
        Ok(_) => CheckOutcome::Passes,
        Err(error) if error.code == "EXPECT_FAILED" => CheckOutcome::Fails(error.message.clone()),
        Err(error) => CheckOutcome::Error {
            code: error.code.clone(),
            message: error.message.clone(),
        },
    }
}

/// The file «Abrir evidencia» opens: the portable report when the export wrote one as
/// HTML, else the 038 viewer.
pub fn evidence_path(export: &Value) -> Option<String> {
    export["report"]["path"]
        .as_str()
        .filter(|path| path.ends_with(".html"))
        .or_else(|| export["viewer"].as_str())
        .map(str::to_string)
}

// ---------------------------------------------------------------------------------------
// Simulations (R05)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct SimRow {
    pub field: &'static str,
    pub kind: SimulationKind,
    pub values: &'static [&'static str],
    /// What the space simulates now (`None` = the site sees the real preference).
    pub value: Option<String>,
}

pub fn simulation_rows(state: &EmulationState) -> Vec<SimRow> {
    SIMULATIONS
        .iter()
        .map(|simulation| SimRow {
            field: simulation.field,
            kind: simulation.kind,
            values: simulation.values,
            value: simulation_value(state, simulation.field).map(str::to_string),
        })
        .collect()
}

/// Set one simulation (`Some`) or remove it (`None`, `clear`): the rest stays.
pub fn simulation_command(space: &str, field: &str, value: Option<&str>) -> Command {
    let params = match value {
        Some(value) => json!({"space": space, field: value}),
        None => json!({"space": space, "clear": [field]}),
    };
    command("emulation", params).expect("a valid emulation command")
}

// ---------------------------------------------------------------------------------------
// Comparison (R03)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompareRead {
    #[default]
    Style,
    Align,
}

/// What the person typed in the «Comparar» form.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareInputs {
    pub read: CompareRead,
    pub selector: String,
    pub properties: String,
    pub from: String,
    pub to: String,
    pub axis: String,
    pub mode: String,
    pub tolerance: String,
}

impl Default for CompareInputs {
    fn default() -> Self {
        Self {
            read: CompareRead::Style,
            selector: String::new(),
            properties: "color, font-size, padding, border-radius".into(),
            from: String::new(),
            to: String::new(),
            axis: "x".into(),
            mode: "start".into(),
            tolerance: "1".into(),
        }
    }
}

fn properties_of(text: &str) -> Vec<String> {
    text.split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

/// The spaces to compare: the selected space's review group (selected first), else the
/// selected space and the next open ones; at most four, at least two.
pub fn compare_spaces(selected: &str, group: Option<&[String]>, open: &[String]) -> Vec<String> {
    let mut spaces = vec![selected.to_string()];
    let pool: Vec<&String> = match group {
        Some(members) if members.iter().any(|m| m == selected) => members.iter().collect(),
        _ => open.iter().collect(),
    };
    for space in pool {
        if spaces.len() >= nautaz_protocol::MAX_COMPARE_SPACES {
            break;
        }
        if !spaces.contains(space) {
            spaces.push(space.clone());
        }
    }
    spaces
}

/// The `canopy compare` of the form (validated like an agent's request).
pub fn compare_query(spaces: &[String], inputs: &CompareInputs) -> Result<CanopyQuery, String> {
    let (base, others) = spaces.split_first().ok_or("no space")?;
    let mut params = json!({"space": base, "action": "compare", "spaces": others});
    match inputs.read {
        CompareRead::Style => {
            params["read"] = json!("style");
            params["selector"] = json!(inputs.selector.trim());
            let properties = properties_of(&inputs.properties);
            if !properties.is_empty() {
                params["properties"] = json!(properties);
            }
        }
        CompareRead::Align => {
            params["read"] = json!("align");
            params["from"] = json!({"selector": inputs.from.trim()});
            params["to"] = json!({"selector": inputs.to.trim()});
            params["axis"] = json!(inputs.axis);
            params["mode"] = json!(inputs.mode);
            let tolerance = inputs.tolerance.trim().replace(',', ".");
            if !tolerance.is_empty() {
                params["tolerance"] = json!(
                    tolerance
                        .parse::<f64>()
                        .map_err(|_| "tolerance".to_string())?
                );
            }
        }
    }
    let query: CanopyQuery = serde_json::from_value(params).map_err(|e| e.to_string())?;
    query.parse().map_err(|e| e.message)?;
    Ok(query)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompareColumn {
    pub space: String,
    pub viewport: Value,
    pub status: String,
    pub total: Option<u64>,
    /// Matches of an ambiguous read (selector or ref).
    pub matches: Vec<String>,
    pub note: Option<String>,
    /// Style values of a resolved read (for the proposed check).
    pub values: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompareRow {
    pub field: String,
    pub values: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompareView {
    pub read: String,
    pub columns: Vec<CompareColumn>,
    pub differences: Vec<CompareRow>,
    pub same: Vec<String>,
    pub note: Option<String>,
}

pub fn parse_compare(report: &Value) -> CompareView {
    let columns: Vec<CompareColumn> = report["spaces"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .map(|entry| CompareColumn {
                    space: text(&entry["space"]),
                    viewport: entry["viewport"].clone(),
                    status: text(&entry["status"]),
                    total: entry["total"].as_u64(),
                    matches: entry["matches"]
                        .as_array()
                        .map(|matches| {
                            matches
                                .iter()
                                .map(|m| {
                                    m["selector"]
                                        .as_str()
                                        .or(m["ref"].as_str())
                                        .unwrap_or("—")
                                        .to_string()
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    note: entry["reason"]
                        .as_str()
                        .or(entry["error"]["message"].as_str())
                        .map(str::to_string),
                    values: entry["values"].clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    let differences = report["differences"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(|row| CompareRow {
                    field: text(&row["field"]),
                    values: columns
                        .iter()
                        .map(|column| row["values"].get(&column.space).map(text))
                        .collect(),
                })
                .collect()
        })
        .unwrap_or_default();
    CompareView {
        read: text(&report["read"]),
        differences,
        same: report["same"]
            .as_array()
            .map(|same| same.iter().map(text).collect())
            .unwrap_or_default(),
        note: report["note"].as_str().map(str::to_string),
        columns,
    }
}

/// «Proponer comprobación» of a style comparison: the base space's values frozen as a
/// `canopy style` check (only when the base resolved to one element).
pub fn compare_style_check(inputs: &CompareInputs, view: &CompareView) -> Option<Value> {
    let base = view.columns.first().filter(|c| c.status == "ok")?;
    let properties = properties_of(&inputs.properties);
    let query: CanopyQuery = serde_json::from_value(json!({
        "space": base.space, "action": "style", "selector": inputs.selector.trim(),
        "properties": properties,
    }))
    .ok()?;
    style_check(
        &query,
        &json!({"total": 1, "matches": [{"values": base.values}]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Value {
        json!({
            "space": "s1",
            "viewport": {"width": 390, "height": 844, "dpr": 3.0, "touch": true},
            "rules": ["img.alt", "contrast.text", "overflow.document"],
            "summary": {"fail": 2, "review": 1, "unsupported": 0, "pass": 9, "total": 12},
            "findings": [
                {"findingId": "img.alt:1", "ruleId": "img.alt", "status": "fail", "severity": "serious",
                 "locator": {"selector": "img.hero", "verified": true, "ref": "r3"},
                 "summary": "image without a text alternative", "reason": "no alt",
                 "observed": {"alt": null}, "expected": {"alt": "present"},
                 "check": {"op": "audit", "rules": ["img.alt"], "scope": {"selector": "img.hero"}, "assert": true}},
                {"findingId": "contrast.text:2", "ruleId": "contrast.text", "status": "fail", "severity": "serious",
                 "locator": {"role": "button", "name": "Comprar", "ref": "f1:r2", "frame": "iframe#ad"},
                 "summary": "contrast 2.8:1", "reason": "below 4.5", "observed": {"ratio": 2.8}, "expected": {}},
                {"findingId": "contrast.text:3", "ruleId": "contrast.text", "status": "review", "severity": "serious",
                 "locator": {"text": "Sobre degradado"}, "summary": "gradient", "reason": "complex background",
                 "observed": {}, "expected": {}}
            ],
            "eligible": 3, "truncated": false,
            "coverage": {"partial": true, "scanned": 120, "frames": {"uncovered": [{"origin": "x"}]},
                          "notes": ["1 cross-origin frame(s) not audited"]},
            "navigationId": 4
        })
    }

    #[test]
    fn spec043_audit_report_becomes_rows_with_wcag_locator_and_check() {
        let view = parse_audit(&report());
        assert_eq!(view.counts, [2, 1, 0, 9]);
        assert_eq!(view.rows.len(), 3);
        assert_eq!((view.scanned, view.uncovered, view.partial), (120, 1, true));
        let first = &view.rows[0];
        assert_eq!(first.wcag, "1.1.1");
        assert_eq!(first.locator, "img.hero");
        assert_eq!(first.reference.as_deref(), Some("r3"));
        assert_eq!(first.observed, "alt: ");
        assert!(first.check.is_some());
        // A finding in a frame: context first, its ref is not used for the highlight.
        let framed = &view.rows[1];
        assert_eq!(framed.locator, "iframe#ad ›› button \"Comprar\"");
        assert_eq!(framed.reference, None);
        assert!(framed.check.is_none());
        assert_eq!(view.rows[2].locator, "\"Sobre degradado\"");
        assert_eq!(
            viewport_label(&view.viewport, "táctil"),
            "390×844 · DPR 3 · táctil"
        );
    }

    #[test]
    fn spec043_filters_by_status_rule_and_text() {
        let view = parse_audit(&report());
        assert_eq!(
            visible_rows(&view.rows, StatusFilter::All, None, ""),
            [0, 1, 2]
        );
        assert_eq!(
            visible_rows(&view.rows, StatusFilter::Fail, None, ""),
            [0, 1]
        );
        assert_eq!(
            visible_rows(&view.rows, StatusFilter::All, Some("contrast.text"), ""),
            [1, 2]
        );
        assert_eq!(
            visible_rows(&view.rows, StatusFilter::All, None, "COMPRAR"),
            [1]
        );
        assert!(visible_rows(&view.rows, StatusFilter::Pass, None, "").is_empty());
        for filter in StatusFilter::ALL {
            assert_eq!(StatusFilter::parse(filter.as_str()), Some(filter));
        }
    }

    #[test]
    fn spec043_row_actions_build_valid_commands() {
        let view = parse_audit(&report());
        let Some(Command::Canopy(query)) = highlight_command("s1", &view.rows[0]) else {
            panic!("highlight")
        };
        assert_eq!(query.reference.as_deref(), Some("r3"));
        query.parse().unwrap();
        // In a frame: nothing reachable from the top document.
        assert!(highlight_command("s1", &view.rows[1]).is_none());
        let check = view.rows[0].check.clone().unwrap();
        let Command::Audit(audit) = check_command("s1", &check).unwrap() else {
            panic!("audit")
        };
        assert!(audit.assert && audit.space == "s1");
        audit.validate().unwrap();
        assert!(check_command("s1", &json!({"op": "click", "x": 1})).is_err());
        assert!(matches!(
            check_command(
                "s1",
                &json!({"op":"canopy","action":"style","selector":".a","expect":{"color":"red"}})
            ),
            Ok(Command::Canopy(_))
        ));
        assert!(matches!(audit_command("s1"), Command::Audit(_)));
    }

    #[test]
    fn spec043_check_outcome_separates_a_defect_from_an_error() {
        assert_eq!(check_outcome(&Ok(json!({}))), CheckOutcome::Passes);
        let defect = CommandError::new("EXPECT_FAILED", "audit found 1 failing result(s)");
        assert!(matches!(
            check_outcome(&Err(defect)),
            CheckOutcome::Fails(_)
        ));
        let gone = CommandError::new("ELEMENT_NOT_FOUND", "no match");
        assert!(matches!(
            check_outcome(&Err(gone)),
            CheckOutcome::Error { .. }
        ));
    }

    #[test]
    fn spec043_evidence_opens_the_html_report_else_the_viewer() {
        assert_eq!(
            evidence_path(
                &json!({"viewer": "/e/index.html", "report": {"path": "/e/report.html"}})
            )
            .as_deref(),
            Some("/e/report.html")
        );
        assert_eq!(
            evidence_path(&json!({"viewer": "/e/index.html", "report": {"path": "/e/report.zip"}}))
                .as_deref(),
            Some("/e/index.html")
        );
        assert_eq!(evidence_path(&json!({})), None);
    }

    #[test]
    fn spec043_r05_simulation_rows_and_commands() {
        let state: EmulationState = serde_json::from_value(
            json!({"colorScheme": "dark", "visionDeficiency": "protanopia"}),
        )
        .unwrap();
        let rows = simulation_rows(&state);
        assert_eq!(rows.len(), SIMULATIONS.len());
        assert_eq!(rows[0].value.as_deref(), Some("dark"));
        assert_eq!(rows[2].value, None);
        assert_eq!(rows[5].kind, SimulationKind::Rendering);
        let set = simulation_command("s1", "contrast", Some("more"));
        set.validate().unwrap();
        let Command::Emulation {
            contrast, clear, ..
        } = set
        else {
            panic!("emulation")
        };
        assert_eq!((contrast.as_deref(), clear.len()), (Some("more"), 0));
        let remove = simulation_command("s1", "visionDeficiency", None);
        remove.validate().unwrap();
        let Command::Emulation { clear, .. } = remove else {
            panic!("emulation")
        };
        assert_eq!(clear, vec!["visionDeficiency".to_string()]);
    }

    #[test]
    fn spec043_r03_compare_spaces_prefer_the_group() {
        let open: Vec<String> = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
        let group: Vec<String> = ["c", "e"].map(String::from).to_vec();
        assert_eq!(compare_spaces("e", Some(&group), &open), ["e", "c"]);
        assert_eq!(
            compare_spaces("b", Some(&group), &open),
            ["b", "a", "c", "d"]
        );
        assert_eq!(compare_spaces("a", None, &["a".to_string()]), ["a"]);
    }

    #[test]
    fn spec043_r03_compare_query_is_validated_like_an_agent_request() {
        let spaces: Vec<String> = ["s1", "s2"].map(String::from).to_vec();
        let style = CompareInputs {
            selector: ".cta".into(),
            properties: "color, font-size".into(),
            ..Default::default()
        };
        let query = compare_query(&spaces, &style).unwrap();
        assert_eq!(query.read.as_deref(), Some("style"));
        assert_eq!(query.spaces.as_deref(), Some(&["s2".to_string()][..]));
        let empty = CompareInputs::default();
        assert!(compare_query(&spaces, &empty).is_err(), "no selector");
        let align = CompareInputs {
            read: CompareRead::Align,
            from: "h2".into(),
            to: "#city".into(),
            tolerance: "0,5".into(),
            ..Default::default()
        };
        assert_eq!(compare_query(&spaces, &align).unwrap().tolerance, Some(0.5));
        let bad = CompareInputs {
            tolerance: "x".into(),
            ..align
        };
        assert!(compare_query(&spaces, &bad).is_err());
        assert!(compare_query(&spaces[..1], &style).is_err(), "one space");
    }

    #[test]
    fn spec043_r03_compare_report_has_columns_states_and_differences() {
        let report = json!({
            "read": "style",
            "spaces": [
                {"space": "s1", "status": "ok", "viewport": {"width": 390}, "values": {"color": "rgb(1, 2, 3)", "font-size": "16px"}},
                {"space": "s2", "status": "ok", "viewport": {"width": 1440}, "values": {"color": "rgb(1, 2, 3)", "font-size": "20px"}},
                {"space": "s3", "status": "ambiguous", "total": 3, "matches": [{"selector": ".cta:nth-of-type(1)"}, {"ref": "r9"}]},
                {"space": "s4", "status": "notFound"}
            ],
            "differences": [{"field": "font-size", "values": {"s1": "16px", "s2": "20px"}}],
            "same": ["color"]
        });
        let view = parse_compare(&report);
        assert_eq!(view.columns.len(), 4);
        assert_eq!(view.columns[2].matches, [".cta:nth-of-type(1)", "r9"]);
        assert_eq!(view.columns[2].total, Some(3));
        assert_eq!(view.columns[3].status, "notFound");
        assert_eq!(
            view.differences[0].values,
            [Some("16px".into()), Some("20px".into()), None, None]
        );
        assert_eq!(view.same, ["color"]);
        let inputs = CompareInputs {
            selector: ".cta".into(),
            properties: "color, font-size".into(),
            ..Default::default()
        };
        let check = compare_style_check(&inputs, &view).unwrap();
        assert_eq!(
            check["expect"],
            json!({"color": "rgb(1, 2, 3)", "font-size": "16px"})
        );
    }
}
