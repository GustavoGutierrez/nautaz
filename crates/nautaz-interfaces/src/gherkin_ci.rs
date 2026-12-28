//! Spec 044-B (E05): what a CI needs from a Gherkin run — why each scenario failed
//! (assertion, timeout, cancellation or infrastructure), the process exit code for it,
//! retries with Maven Surefire `flakyFailure`/`rerunFailure`, and CTRF 0.3.0 results.
//! Pure (TDD); the runner fills [`ScenarioResult`] and calls these.

use crate::gherkin_runner::{RunReport, ScenarioResult};
use nautaz_protocol::{CTRF_SPEC_VERSION, rfc3339_utc};
use serde_json::{Value, json};

/// Exit codes of `nautaz gherkin` (a run). `2` stays usage, input and load errors.
pub const EXIT_PASSED: i32 = 0;
pub const EXIT_ASSERTION: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_INFRASTRUCTURE: i32 = 3;
pub const EXIT_TIMEOUT: i32 = 4;
pub const EXIT_CANCELLED: i32 = 5;

/// Why a scenario did not pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Failure {
    /// The page did not do what the scenario says (expect, missing element, unknown step).
    Assertion,
    /// A wait, action or plan ran out of time.
    Timeout,
    /// The daemon, the engine or the socket failed: nothing about the page is known.
    Infrastructure,
    /// `cancel`, or the runner got SIGINT/SIGTERM.
    Cancelled,
}

impl Failure {
    pub fn as_str(self) -> &'static str {
        match self {
            Failure::Assertion => "assertion",
            Failure::Timeout => "timeout",
            Failure::Infrastructure => "infrastructure",
            Failure::Cancelled => "cancelled",
        }
    }

    pub fn exit_code(self) -> i32 {
        match self {
            Failure::Assertion => EXIT_ASSERTION,
            Failure::Timeout => EXIT_TIMEOUT,
            Failure::Infrastructure => EXIT_INFRASTRUCTURE,
            Failure::Cancelled => EXIT_CANCELLED,
        }
    }

    /// Precedence for the process exit code: the reason most likely to make every other
    /// result meaningless wins (cancelled > infrastructure > timeout > assertion).
    fn rank(self) -> u8 {
        match self {
            Failure::Assertion => 0,
            Failure::Timeout => 1,
            Failure::Infrastructure => 2,
            Failure::Cancelled => 3,
        }
    }

    /// Whether `--retries` may run the scenario again (never after a cancel or an
    /// infrastructure failure: a re-run would hide them).
    pub fn retryable(self) -> bool {
        matches!(self, Failure::Assertion | Failure::Timeout)
    }

    /// JUnit: assertions and timeouts are `<failure>`, the rest `<error>`.
    fn junit_element(self) -> &'static str {
        match self {
            Failure::Assertion | Failure::Timeout => "failure",
            Failure::Infrastructure | Failure::Cancelled => "error",
        }
    }

    fn ctrf_status(self) -> &'static str {
        match self {
            Failure::Assertion | Failure::Timeout => "failed",
            Failure::Infrastructure | Failure::Cancelled => "other",
        }
    }
}

/// The failure class of an error code.
pub fn classify_code(code: &str) -> Failure {
    match code {
        "CANCELLED" | "PLAN_CANCELLED" => Failure::Cancelled,
        "WAIT_TIMEOUT" | "ACT_TIMEOUT" | "PLAN_TIMEOUT" | "EVALUATE_TIMEOUT"
        | "INPUT_NOT_RECEIVED" => Failure::Timeout,
        "GHERKIN_DAEMON"
        | "CLI_INVALID_RESPONSE"
        | "DAEMON_ERROR"
        | "ENGINE_UNAVAILABLE"
        // Spec 057 (N05): the daemon runs, but has no browser engine.
        | nautaz_protocol::ENGINE_NOT_INSTALLED
        // Spec 056: no engine for the space, or the process of its engine failed.
        | nautaz_protocol::ENGINE_NOT_SELECTED
        | nautaz_protocol::ENGINE_IPC_INCOMPATIBLE
        | nautaz_protocol::ENGINE_WORKER_EXITED
        | nautaz_protocol::ENGINE_WORKER_TIMEOUT
        | "ENGINE_START_FAILED"
        | "RENDERER_CRASHED"
        | "SPACE_LIMIT"
        | "SHUTTING_DOWN"
        | "INTERNAL"
        // Spec 053 (H10): no person to take over (`--ci`, or no window to show it).
        | "HANDOFF_NO_PERSON"
        | "NO_DESKTOP" => Failure::Infrastructure,
        code if code.starts_with("SOCKET_") => Failure::Infrastructure,
        _ => Failure::Assertion,
    }
}

/// A failed attempt kept when `--retries` ran the scenario again.
#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    pub failure: Failure,
    pub message: String,
    pub duration_ms: u64,
    /// Spec 044-C: the failed attempt's evidence (`--evidence`), kept next to the pass.
    pub evidence: Option<Value>,
}

/// The failed step's or the scenario's error, with its class.
pub fn scenario_failure(scenario: &ScenarioResult) -> Option<(Failure, String)> {
    if scenario.not_run.is_some() {
        return None;
    }
    if let Some(step) = scenario.steps.iter().find(|step| step.error.is_some()) {
        // A plan that did not complete carries the code of the step that stopped it.
        let inner = step
            .details
            .as_ref()
            .and_then(|details| details["planError"]["code"].as_str());
        let code = match (step.code.as_deref(), inner) {
            (Some("PLAN_FAILED"), Some(inner)) => inner,
            (code, _) => code.unwrap_or(""),
        };
        let failure = classify_code(code);
        return Some((failure, step.error.clone().unwrap_or_default()));
    }
    scenario.error.as_ref().map(|error| {
        (
            classify_code(scenario.error_code.as_deref().unwrap_or("GHERKIN_DAEMON")),
            error.clone(),
        )
    })
}

/// `passed`, `flaky` (passed after a retry), `skipped` (never ran: the run stopped
/// before it) or the failure class.
pub fn scenario_status(scenario: &ScenarioResult) -> &'static str {
    if scenario.not_run.is_some() {
        return "skipped";
    }
    match scenario_failure(scenario) {
        Some((failure, _)) => failure.as_str(),
        None if !scenario.attempts.is_empty() => "flaky",
        None => "passed",
    }
}

/// The process exit code of a run (flaky scenarios pass).
pub fn exit_code(report: &RunReport) -> i32 {
    let failures = report
        .scenarios
        .iter()
        .filter_map(|scenario| scenario_failure(scenario).map(|(failure, _)| failure));
    let not_run = report
        .scenarios
        .iter()
        .filter_map(|scenario| scenario.not_run.as_deref().map(classify_code));
    failures
        .chain(not_run)
        .max_by_key(|failure| failure.rank())
        .map_or(EXIT_PASSED, Failure::exit_code)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The JUnit elements after `<properties>`/`<system-out>` of one test case: the failure
/// (`<failure type="assertion|timeout">` or `<error type="infrastructure|cancelled">`),
/// `<skipped>` for a scenario that never ran, and Surefire's `rerunFailure`/`rerunError`
/// (failed again) or `flakyFailure`/`flakyError` (passed later) for retried attempts.
pub fn junit_outcome(scenario: &ScenarioResult) -> String {
    let mut xml = String::new();
    if let Some(reason) = &scenario.not_run {
        xml.push_str(&format!(
            "    <skipped message=\"{}\"/>\n",
            xml_escape(&format!("not run: the run stopped ({reason})"))
        ));
        return xml;
    }
    let attempt = |kind: &str, failure: Failure, message: &str| {
        let element = if failure.junit_element() == "failure" {
            format!("{kind}Failure")
        } else {
            format!("{kind}Error")
        };
        format!(
            "    <{element} message=\"{m}\" type=\"{t}\"><stackTrace>{m}</stackTrace></{element}>\n",
            m = xml_escape(message),
            t = failure.as_str()
        )
    };
    match scenario_failure(scenario) {
        Some((failure, message)) => {
            // Surefire: the first run is the failure; later runs are rerunFailure.
            let (first_failure, first_message) = scenario
                .attempts
                .first()
                .map(|a| (a.failure, a.message.clone()))
                .unwrap_or((failure, message.clone()));
            let element = first_failure.junit_element();
            xml.push_str(&format!(
                "    <{element} message=\"{m}\" type=\"{t}\">{m}</{element}>\n",
                m = xml_escape(&first_message),
                t = first_failure.as_str()
            ));
            if !scenario.attempts.is_empty() {
                for a in &scenario.attempts[1..] {
                    xml.push_str(&attempt("rerun", a.failure, &a.message));
                }
                xml.push_str(&attempt("rerun", failure, &message));
            }
        }
        None => {
            for a in &scenario.attempts {
                xml.push_str(&attempt("flaky", a.failure, &a.message));
            }
        }
    }
    xml
}

/// `(failures, errors, skipped)` counts for the `<testsuite>`.
pub fn junit_counts(scenarios: &[ScenarioResult]) -> (usize, usize, usize) {
    let mut counts = (0, 0, 0);
    for scenario in scenarios {
        if scenario.not_run.is_some() {
            counts.2 += 1;
        } else if let Some((failure, _)) = scenario_failure(scenario) {
            if failure.junit_element() == "failure" {
                counts.0 += 1;
            } else {
                counts.1 += 1;
            }
        }
    }
    counts
}

/// CTRF 0.3.0 results of a run: one test per scenario.
pub fn ctrf_run_report(report: &RunReport, start_ms: u64, stop_ms: u64) -> Value {
    let version = env!("CARGO_PKG_VERSION");
    let tests: Vec<Value> = report
        .scenarios
        .iter()
        .map(|scenario| {
            let status = scenario_status(scenario);
            let mut test = json!({
                "name": format!("{}: {}", report.feature, scenario.name),
                "status": match status {
                    "passed" | "flaky" => "passed",
                    "skipped" => "skipped",
                    _ => scenario_failure(scenario).map_or("failed", |(f, _)| f.ctrf_status()),
                },
                "rawStatus": status,
                "duration": scenario.duration_ms,
                "suite": [report.feature],
                "filePath": report.path,
                "tags": scenario.tags,
                "retries": scenario.attempts.len(),
                "flaky": status == "flaky",
                "type": "e2e",
                "steps": scenario.steps.iter().filter(|s| s.status != "skipped" || s.error.is_some())
                    .map(|s| json!({
                        "name": format!("{} {}", s.keyword, s.text),
                        "status": match s.status.as_str() {
                            "passed" => "passed",
                            "failed" => "failed",
                            _ => "skipped",
                        },
                    }))
                    .collect::<Vec<_>>(),
            });
            let mut extra = serde_json::Map::new();
            if let Some((failure, message)) = scenario_failure(scenario) {
                test["message"] = json!(message);
                extra.insert("nautaz.failure".into(), json!(failure.as_str()));
            }
            if let Some(reason) = &scenario.not_run {
                test["message"] = json!(format!("not run: the run stopped ({reason})"));
                extra.insert("nautaz.notRun".into(), json!(reason));
            }
            if !scenario.attempts.is_empty() {
                extra.insert(
                    "nautaz.attempts".into(),
                    json!(scenario.attempts.iter().map(|a| {
                        let mut attempt = json!({
                            "failure": a.failure.as_str(), "message": a.message, "durationMs": a.duration_ms,
                        });
                        if let Some(evidence) = &a.evidence {
                            attempt["evidence"] = evidence.clone();
                        }
                        attempt
                    }).collect::<Vec<_>>()),
                );
            }
            if let Some(evidence) = &scenario.evidence {
                let mut attachments = Vec::new();
                if let Some(path) = evidence["report"].as_str() {
                    let content_type = if path.ends_with(".zip") { "application/zip" } else { "text/html" };
                    attachments.push(json!({"name": "report", "contentType": content_type, "path": path}));
                }
                if let Some(path) = evidence["timeline"].as_str() {
                    attachments.push(json!({"name": "timeline", "contentType": "application/json", "path": path}));
                }
                if !attachments.is_empty() {
                    test["attachments"] = json!(attachments);
                }
                extra.insert("nautaz.evidence".into(), evidence.clone());
            }
            if let Some(engine) = &scenario.engine {
                test["browser"] = json!(format!(
                    "{} {}",
                    engine["name"].as_str().unwrap_or_default(),
                    engine["version"].as_str().unwrap_or_default()
                ));
                extra.insert("nautaz.engine".into(), engine.clone());
            }
            if !extra.is_empty() {
                test["extra"] = Value::Object(extra);
            }
            test
        })
        .collect();
    let count = |status: &str| tests.iter().filter(|t| t["status"] == status).count();
    json!({
        "reportFormat": "CTRF",
        "specVersion": CTRF_SPEC_VERSION,
        "timestamp": rfc3339_utc(stop_ms),
        "generatedBy": format!("Nautaz Browser {version}"),
        "results": {
            "tool": {"name": "nautaz-gherkin", "version": version},
            "summary": {
                "tests": tests.len(),
                "passed": count("passed"),
                "failed": count("failed"),
                "skipped": count("skipped"),
                "pending": 0,
                "other": count("other"),
                "flaky": tests.iter().filter(|t| t["flaky"] == true).count(),
                "start": start_ms,
                "stop": stop_ms,
                "duration": stop_ms.saturating_sub(start_ms),
            },
            "tests": tests,
        },
        "extra": {"nautaz.exitCode": exit_code(report)},
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gherkin_runner::StepResult;
    use nautaz_protocol::validate_ctrf;

    fn step(status: &str, code: Option<&str>) -> StepResult {
        StepResult {
            keyword: "Then".into(),
            text: "I see \"Hi\"".into(),
            status: status.into(),
            duration_ms: 5,
            error: code.map(|c| format!("line 3: {c}: boom <x>")),
            line: 3,
            code: code.map(str::to_string),
            details: None,
            definitions: Vec::new(),
            captures: Vec::new(),
        }
    }

    fn scenario(name: &str, code: Option<&str>) -> ScenarioResult {
        ScenarioResult {
            name: name.into(),
            tags: vec!["@ci".into()],
            steps: vec![
                step("passed", None),
                step(if code.is_some() { "failed" } else { "passed" }, code),
            ],
            duration_ms: 40,
            ..Default::default()
        }
    }

    fn report(scenarios: Vec<ScenarioResult>) -> RunReport {
        RunReport {
            feature: "CI".into(),
            path: "ci.feature".into(),
            scenarios,
            duration_ms: 100,
        }
    }

    #[test]
    fn n05_a_missing_engine_is_infrastructure() {
        let failure = classify_code("ENGINE_NOT_INSTALLED");
        assert_eq!(failure, Failure::Infrastructure);
        assert_eq!(failure.exit_code(), EXIT_INFRASTRUCTURE);
        assert!(!failure.retryable());
    }

    #[test]
    fn e05_codes_are_classified() {
        assert_eq!(classify_code("EXPECT_FAILED"), Failure::Assertion);
        assert_eq!(classify_code("ELEMENT_NOT_FOUND"), Failure::Assertion);
        assert_eq!(classify_code("UNKNOWN_STEP"), Failure::Assertion);
        assert_eq!(classify_code("WAIT_TIMEOUT"), Failure::Timeout);
        assert_eq!(classify_code("PLAN_TIMEOUT"), Failure::Timeout);
        assert_eq!(classify_code("INPUT_NOT_RECEIVED"), Failure::Timeout);
        assert_eq!(classify_code("CANCELLED"), Failure::Cancelled);
        assert_eq!(classify_code("PLAN_CANCELLED"), Failure::Cancelled);
        assert_eq!(classify_code("GHERKIN_DAEMON"), Failure::Infrastructure);
        assert_eq!(classify_code("SOCKET_CONNECT"), Failure::Infrastructure);
        assert_eq!(classify_code("RENDERER_CRASHED"), Failure::Infrastructure);
        // Spec 053 (H10): no person in CI (or no window to show the handoff).
        assert_eq!(classify_code("HANDOFF_NO_PERSON"), Failure::Infrastructure);
        assert_eq!(classify_code("NO_DESKTOP"), Failure::Infrastructure);
        assert!(Failure::Assertion.retryable() && Failure::Timeout.retryable());
        assert!(!Failure::Cancelled.retryable() && !Failure::Infrastructure.retryable());
    }

    #[test]
    fn e05_exit_code_precedence() {
        assert_eq!(exit_code(&report(vec![scenario("a", None)])), 0);
        let a = scenario("a", Some("EXPECT_FAILED"));
        let t = scenario("t", Some("WAIT_TIMEOUT"));
        let i = scenario("i", Some("GHERKIN_DAEMON"));
        let c = scenario("c", Some("CANCELLED"));
        assert_eq!(exit_code(&report(vec![a.clone()])), 1);
        assert_eq!(exit_code(&report(vec![a.clone(), t.clone()])), 4);
        assert_eq!(exit_code(&report(vec![t.clone(), i.clone(), a.clone()])), 3);
        assert_eq!(exit_code(&report(vec![i, c, t, a])), 5);
        // A plan stopped by its deadline is a timeout, by an expect an assertion.
        let mut plan = scenario("p", Some("PLAN_FAILED"));
        plan.steps[1].details = Some(json!({"planError": {"code": "PLAN_TIMEOUT"}}));
        assert_eq!(exit_code(&report(vec![plan.clone()])), 4);
        plan.steps[1].details = Some(json!({"planError": {"code": "EXPECT_FAILED"}}));
        assert_eq!(exit_code(&report(vec![plan])), 1);
        // A scenario that never ran carries the reason of the stop.
        let mut skipped = scenario("s", None);
        skipped.not_run = Some("CANCELLED".into());
        assert_eq!(exit_code(&report(vec![scenario("a", None), skipped])), 5);
        // A scenario-level error (space.close) without a code is infrastructure.
        let mut closing = scenario("x", None);
        closing.error = Some("space.close s1: boom".into());
        assert_eq!(exit_code(&report(vec![closing])), 3);
        // Flaky passes.
        let mut flaky = scenario("f", None);
        flaky.attempts = vec![Attempt {
            failure: Failure::Assertion,
            message: "m".into(),
            duration_ms: 1,
            evidence: None,
        }];
        assert_eq!(scenario_status(&flaky), "flaky");
        assert_eq!(exit_code(&report(vec![flaky])), 0);
    }

    #[test]
    fn e05_junit_outcomes_follow_surefire() {
        let a = scenario("a", Some("EXPECT_FAILED"));
        let out = junit_outcome(&a);
        assert!(
            out.contains(
                "<failure message=\"line 3: EXPECT_FAILED: boom &lt;x&gt;\" type=\"assertion\">"
            ),
            "{out}"
        );
        assert!(junit_outcome(&scenario("t", Some("WAIT_TIMEOUT"))).contains("<failure message"));
        assert!(junit_outcome(&scenario("t", Some("WAIT_TIMEOUT"))).contains("type=\"timeout\""));
        assert!(
            junit_outcome(&scenario("c", Some("CANCELLED"))).contains(
                "<error message=\"line 3: CANCELLED: boom &lt;x&gt;\" type=\"cancelled\">"
            )
        );
        assert!(
            junit_outcome(&scenario("i", Some("SOCKET_IO"))).contains("type=\"infrastructure\"")
        );
        let mut skipped = scenario("s", None);
        skipped.not_run = Some("CANCELLED".into());
        assert_eq!(
            junit_outcome(&skipped),
            "    <skipped message=\"not run: the run stopped (CANCELLED)\"/>\n"
        );
        assert_eq!(junit_outcome(&scenario("p", None)), "");
        // Retried and failed again: first run is <failure>, later runs rerunFailure.
        let mut rerun = scenario("r", Some("EXPECT_FAILED"));
        rerun.attempts = vec![
            Attempt {
                failure: Failure::Timeout,
                message: "first".into(),
                duration_ms: 1,
                evidence: None,
            },
            Attempt {
                failure: Failure::Assertion,
                message: "second".into(),
                duration_ms: 1,
                evidence: None,
            },
        ];
        let out = junit_outcome(&rerun);
        assert!(
            out.starts_with("    <failure message=\"first\" type=\"timeout\">first</failure>\n"),
            "{out}"
        );
        assert!(out.contains("<rerunFailure message=\"second\" type=\"assertion\"><stackTrace>second</stackTrace></rerunFailure>"));
        assert_eq!(out.matches("<rerunFailure").count(), 2);
        // Passed after a retry: flakyFailure only, no <failure>.
        let mut flaky = scenario("f", None);
        flaky.attempts = vec![Attempt {
            failure: Failure::Assertion,
            message: "once".into(),
            duration_ms: 1,
            evidence: None,
        }];
        let out = junit_outcome(&flaky);
        assert_eq!(
            out,
            "    <flakyFailure message=\"once\" type=\"assertion\"><stackTrace>once</stackTrace></flakyFailure>\n"
        );
        let all = [a, scenario("c", Some("CANCELLED")), skipped, flaky];
        assert_eq!(junit_counts(&all), (1, 1, 1));
    }

    #[test]
    fn m07_ctrf_and_junit_say_the_engine() {
        let mut one = scenario("a", None);
        one.engine = Some(json!({"name": "firefox", "version": "162.0", "build": "b<1>"}));
        let doc = ctrf_run_report(&report(vec![one.clone(), scenario("b", None)]), 1, 2);
        nautaz_protocol::validate_ctrf(&doc).unwrap();
        let tests = &doc["results"]["tests"];
        assert_eq!(tests[0]["browser"], "firefox 162.0");
        assert_eq!(tests[0]["extra"]["nautaz.engine"]["build"], "b<1>");
        assert!(tests[1].get("browser").is_none());
        let xml = crate::gherkin_runner::junit_report("CI", &[one]);
        assert!(
            xml.contains("name=\"nautaz.engine\" value=\"firefox\""),
            "{xml}"
        );
        assert!(xml.contains("name=\"nautaz.engine.build\" value=\"b&lt;1&gt;\""));
        assert_eq!(
            classify_code("ENGINE_WORKER_EXITED"),
            Failure::Infrastructure
        );
    }

    #[test]
    fn e05_ctrf_is_valid_and_carries_the_class() {
        let mut flaky = scenario("f", None);
        flaky.attempts = vec![Attempt {
            failure: Failure::Timeout,
            message: "slow".into(),
            duration_ms: 3,
            evidence: None,
        }];
        flaky.evidence =
            Some(json!({"report": "/e/s/report.html", "timeline": "/e/s/timeline.json"}));
        let mut skipped = scenario("s", None);
        skipped.not_run = Some("CANCELLED".into());
        let run = report(vec![
            scenario("ok", None),
            scenario("a", Some("EXPECT_FAILED")),
            scenario("c", Some("CANCELLED")),
            flaky,
            skipped,
        ]);
        let doc = ctrf_run_report(&run, 1_000, 2_000);
        validate_ctrf(&doc).unwrap();
        let tests = doc["results"]["tests"].as_array().unwrap();
        let statuses: Vec<(&str, &str)> = tests
            .iter()
            .map(|t| {
                (
                    t["status"].as_str().unwrap(),
                    t["rawStatus"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            statuses,
            [
                ("passed", "passed"),
                ("failed", "assertion"),
                ("other", "cancelled"),
                ("passed", "flaky"),
                ("skipped", "skipped")
            ]
        );
        assert_eq!(tests[3]["retries"], 1);
        assert_eq!(tests[3]["flaky"], true);
        assert_eq!(tests[3]["attachments"][0]["path"], "/e/s/report.html");
        assert_eq!(tests[1]["extra"]["nautaz.failure"], "assertion");
        let summary = &doc["results"]["summary"];
        assert_eq!(
            (
                summary["passed"].as_u64(),
                summary["failed"].as_u64(),
                summary["other"].as_u64(),
                summary["skipped"].as_u64(),
                summary["flaky"].as_u64()
            ),
            (Some(2), Some(1), Some(1), Some(1), Some(1))
        );
        assert_eq!(doc["extra"]["nautaz.exitCode"], 5);
        assert_eq!(doc["timestamp"], "1970-01-01T00:00:02Z");
    }
}
