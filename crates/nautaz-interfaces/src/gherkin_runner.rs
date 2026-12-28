//! F32 native Gherkin runner; spec 025 makes it deterministic: steps resolve through the
//! static Cucumber Expressions registry (`crate::gherkin`), arguments (DataTables and
//! DocStrings) always mean something, and elements are located with `find`/`expect`.
//! Pure parsing/registry/report logic is unit-tested; the daemon transport is exercised
//! by E2E.

use crate::cli::{GherkinMode, GherkinOptions};
use crate::client::daemon_call;
use crate::gherkin::args::{FormValue, StepArgument, inject_plan_secrets, plan_secret_refs};
use crate::gherkin::expr::Capture;
use crate::gherkin::messages::{self, MessageInput, PickleRun};
use crate::gherkin::params::canonical_secret_name;
#[cfg(test)]
use crate::gherkin::steps::registry;
use crate::gherkin::steps::{Registry, Resolved, registry_for};
use crate::gherkin::suggest;
pub use crate::gherkin_ci::Attempt;
use crate::gherkin_ci::{Failure, scenario_failure, scenario_status};
use gherkin::{Feature, GherkinEnv, Scenario, Step};
use nautaz_protocol::{
    CommandError, ENGINE_NOT_INSTALLED, ElementState, EngineName, MAX_TIMEOUT_MS,
    is_interactive_role,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use url::Url;

pub use crate::gherkin::steps::{StepAction, parse_step};

/// Default per-step timeout; `--step-timeout` overrides it (spec 031 R3).
pub const STEP_TIMEOUT_MS: u64 = crate::gherkin::params::DEFAULT_STEP_TIMEOUT_MS;
pub const DEFAULT_VIEWPORT_WIDTH: u32 = 1280;
pub const DEFAULT_VIEWPORT_HEIGHT: u32 = 800;
pub const MAX_WAIT_MS: u64 = crate::gherkin::params::MAX_WAIT_MS;
/// Pause between two lookups while an element step waits for its element.
pub const LOCATE_POLL_MS: u64 = 100;
/// Candidates listed by `ELEMENT_NOT_FOUND`/`AMBIGUOUS_ELEMENT`.
pub const MAX_ELEMENT_CANDIDATES: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedScenario {
    pub name: String,
    pub tags: Vec<String>,
    pub background: Vec<Step>,
    pub steps: Vec<Step>,
    pub line: usize,
    /// Outline row this scenario comes from (its source line), for Cucumber Messages.
    pub example_row_line: Option<usize>,
    /// Spec 031 R2: index of its `@shared-space` Rule; members share one space.
    pub shared_group: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepResult {
    pub keyword: String,
    pub text: String,
    /// `passed`, `failed` or `skipped` (after a failure or a load error; skipped steps
    /// appear only in Cucumber Messages, not in the JSON/JUnit/human reports).
    pub status: String,
    pub duration_ms: u64,
    pub error: Option<String>,
    /// Source line of the step.
    pub line: usize,
    /// Error code (`UNKNOWN_STEP`, `EXPECT_FAILED`, …).
    pub code: Option<String>,
    /// Structured error details (`expected`/`actual`/`candidates`/`suggestions`), redacted.
    pub details: Option<Value>,
    /// `id/lang` of the definitions the text matched (0 = undefined, 2+ = ambiguous).
    pub definitions: Vec<String>,
    /// Typed parameter values as `(parameter type, capture)`.
    pub captures: Vec<(String, Capture)>,
}

impl StepResult {
    fn new(step: &Step, status: &str) -> Self {
        Self {
            keyword: step.keyword.trim().to_string(),
            text: step.value.clone(),
            status: status.to_string(),
            duration_ms: 0,
            error: None,
            line: step.position.line,
            code: None,
            details: None,
            definitions: Vec::new(),
            captures: Vec::new(),
        }
    }
    fn reported(&self) -> bool {
        self.status != "skipped"
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ScenarioResult {
    pub name: String,
    pub tags: Vec<String>,
    pub steps: Vec<StepResult>,
    pub duration_ms: u64,
    pub error: Option<String>,
    /// Spec 044-B: code of `error` (a scenario-level failure, e.g. `GHERKIN_DAEMON`).
    pub error_code: Option<String>,
    /// Spec 044-B: earlier failed attempts when `--retries` ran it again.
    pub attempts: Vec<Attempt>,
    /// Spec 044-B: the code that stopped the run before this scenario (`CANCELLED`,
    /// `GHERKIN_DAEMON`…): it never ran.
    pub not_run: Option<String>,
    /// Spec 044-B: `--evidence` export of its space (`dir`, `timeline`, `report`, `ctrf`).
    pub evidence: Option<Value>,
    /// Spec 056 (M07): the engine of its space (`name`, `version`, `build`, `source`), as the
    /// daemon says; `None` when it never got one or the daemon does not say.
    pub engine: Option<Value>,
}

impl ScenarioResult {
    pub fn passed(&self) -> bool {
        self.not_run.is_none()
            && self.error.is_none()
            && self.steps.iter().all(|step| step.error.is_none())
    }
}

#[derive(Debug, Clone)]
pub struct RunReport {
    pub feature: String,
    pub path: String,
    pub scenarios: Vec<ScenarioResult>,
    pub duration_ms: u64,
}

impl RunReport {
    pub fn passed(&self) -> bool {
        self.scenarios.iter().all(ScenarioResult::passed)
    }
    pub fn passed_scenarios(&self) -> usize {
        self.scenarios
            .iter()
            .filter(|scenario| scenario.passed())
            .count()
    }
    pub fn failed_scenarios(&self) -> usize {
        self.scenarios.len() - self.passed_scenarios() - self.skipped_scenarios()
    }
    /// Spec 044-B: scenarios that never ran because the run stopped.
    pub fn skipped_scenarios(&self) -> usize {
        self.scenarios
            .iter()
            .filter(|scenario| scenario.not_run.is_some())
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagFilter {
    groups: Vec<Vec<String>>,
    excluded: Vec<String>,
}

impl TagFilter {
    /// Repeated `--tags` flags are AND. Commas inside one flag are OR.
    /// A `~@tag` term excludes the tag globally.
    pub fn parse(values: &[String]) -> Result<Self, CommandError> {
        let mut groups = Vec::new();
        let mut excluded = Vec::new();
        for value in values {
            let mut group = Vec::new();
            for raw in value.split(',') {
                let raw = raw.trim();
                if raw.is_empty() {
                    continue;
                }
                if let Some(tag) = raw.strip_prefix('~') {
                    excluded.push(normalize_tag(tag)?);
                } else {
                    group.push(normalize_tag(raw)?);
                }
            }
            if !group.is_empty() {
                groups.push(group);
            }
        }
        Ok(Self { groups, excluded })
    }
    pub fn matches(&self, tags: &[String]) -> bool {
        let normalized: Vec<String> = tags
            .iter()
            .filter_map(|tag| normalize_tag(tag).ok())
            .collect();
        if self
            .excluded
            .iter()
            .any(|excluded| normalized.contains(excluded))
        {
            return false;
        }
        self.groups
            .iter()
            .all(|group| group.iter().any(|tag| normalized.contains(tag)))
    }
}

fn normalize_tag(tag: &str) -> Result<String, CommandError> {
    let tag = tag.trim();
    if tag.is_empty() || tag.chars().any(char::is_whitespace) {
        return Err(CommandError::new(
            "INVALID_TAG",
            "tags must be non-empty and contain no whitespace",
        ));
    }
    Ok(if tag.starts_with('@') {
        tag.to_string()
    } else {
        format!("@{tag}")
    })
}

#[derive(Debug)]
pub struct SecretStore {
    values: BTreeMap<String, String>,
    resolved: Mutex<Vec<String>>,
}

impl SecretStore {
    pub fn from_cli(specs: &[String]) -> Result<Self, CommandError> {
        let mut values = BTreeMap::new();
        for spec in specs {
            let (name, value) = spec
                .split_once('=')
                .ok_or_else(|| CommandError::new("INVALID_SECRET", "secret must be NAME=VALUE"))?;
            let name = canonical_secret_name(name);
            if name.is_empty() {
                return Err(CommandError::new("INVALID_SECRET", "secret name is empty"));
            }
            values.insert(name, value.to_string());
        }
        Ok(Self {
            values,
            resolved: Mutex::new(Vec::new()),
        })
    }
    pub fn resolve(&self, name: &str) -> Result<String, CommandError> {
        let name = canonical_secret_name(name);
        if let Some(value) = self.values.get(&name) {
            return Ok(value.clone());
        }
        let env_name = format!("NAUTAZ_SECRET_{name}");
        if let Ok(value) = std::env::var(&env_name) {
            self.resolved.lock().unwrap().push(value.clone());
            return Ok(value);
        }
        Err(CommandError::new(
            "SECRET_NOT_FOUND",
            format!("secret {name} is not configured"),
        ))
    }
    pub fn redact(&self, text: &str) -> String {
        let mut values: Vec<String> = self.values.values().cloned().collect();
        values.extend(self.resolved.lock().unwrap().iter().cloned());
        values.retain(|value| !value.is_empty());
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        let mut redacted = text.to_string();
        for value in values {
            redacted = redacted.replace(&value, "[redacted]");
        }
        redacted
    }
}

impl SecretStore {
    /// Redact every string of a JSON value (details, Cucumber Messages).
    pub fn redact_value(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.redact(text)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|item| self.redact_value(item)).collect())
            }
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(key, item)| (key.clone(), self.redact_value(item)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

/// The feature language: the `# language:` header, else the first of `en`, `es` that parses.
fn parse_feature_with_language(text: &str) -> Result<(Feature, String), CommandError> {
    let language = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("# language:"))
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let languages: Vec<&str> = match language {
        Some(language) => vec![language],
        None => vec!["en", "es"],
    };
    let mut last_error = None;
    for language in languages {
        let env = GherkinEnv::new(language).map_err(|error| {
            CommandError::new(
                "GHERKIN_PARSE",
                format!("unsupported Gherkin language {language:?}: {error}"),
            )
        })?;
        match Feature::parse(text, env) {
            Ok(feature) => return Ok((feature, language.to_string())),
            Err(error) => last_error = Some(format!("{error:?}")),
        }
    }
    Err(CommandError::new(
        "GHERKIN_PARSE",
        format!(
            "could not parse feature: {}",
            last_error.unwrap_or_else(|| "unknown parse error".into())
        ),
    ))
}

#[cfg(test)]
fn parse_feature_text(text: &str) -> Result<Feature, CommandError> {
    parse_feature_with_language(text).map(|(feature, _)| feature)
}

fn read_feature(path: &Path) -> Result<String, CommandError> {
    std::fs::read_to_string(path).map_err(|error| {
        CommandError::new(
            "GHERKIN_IO",
            format!("could not read feature {}: {error}", path.display()),
        )
    })
}

/// Spec 031 R2: the Rule tag that makes its scenarios share one space.
pub const SHARED_SPACE_TAG: &str = "@shared-space";

fn has_shared_tag(tags: &[String]) -> Result<bool, CommandError> {
    for tag in tags {
        if normalize_tag(tag)? == SHARED_SPACE_TAG {
            return Ok(true);
        }
    }
    Ok(false)
}

fn misplaced_shared_tag(place: &str) -> CommandError {
    CommandError::new(
        "INVALID_FEATURE",
        format!("{SHARED_SPACE_TAG} applies only to a Rule, not to a {place}"),
    )
}

fn expand_feature(feature: &Feature) -> Result<Vec<ExpandedScenario>, CommandError> {
    if has_shared_tag(&feature.tags)? {
        return Err(misplaced_shared_tag("Feature"));
    }
    let feature_tags = feature
        .tags
        .iter()
        .map(|tag| normalize_tag(tag))
        .collect::<Result<Vec<_>, _>>()?;
    let feature_background = feature
        .background
        .as_ref()
        .map(|background| background.steps.clone())
        .unwrap_or_default();
    let mut scenarios = Vec::new();
    for scenario in &feature.scenarios {
        scenarios.extend(expand_scenario(
            scenario,
            &feature_tags,
            &feature_background,
            None,
        )?);
    }
    for (rule_index, rule) in feature.rules.iter().enumerate() {
        let shared = has_shared_tag(&rule.tags)?.then_some(rule_index);
        let mut rule_tags = feature_tags.clone();
        rule_tags.extend(
            rule.tags
                .iter()
                .map(|tag| normalize_tag(tag))
                .collect::<Result<Vec<_>, _>>()?,
        );
        let mut background = feature_background.clone();
        if let Some(rule_background) = &rule.background {
            background.extend(rule_background.steps.clone());
        }
        for scenario in &rule.scenarios {
            scenarios.extend(expand_scenario(scenario, &rule_tags, &background, shared)?);
        }
    }
    Ok(scenarios)
}

fn expand_scenario(
    scenario: &Scenario,
    inherited_tags: &[String],
    background: &[Step],
    shared_group: Option<usize>,
) -> Result<Vec<ExpandedScenario>, CommandError> {
    if has_shared_tag(&scenario.tags)?
        || scenario
            .examples
            .iter()
            .map(|examples| has_shared_tag(&examples.tags))
            .collect::<Result<Vec<_>, _>>()?
            .contains(&true)
    {
        return Err(misplaced_shared_tag("Scenario"));
    }
    let mut tags = inherited_tags.to_vec();
    tags.extend(
        scenario
            .tags
            .iter()
            .map(|tag| normalize_tag(tag))
            .collect::<Result<Vec<_>, _>>()?,
    );
    if scenario.examples.is_empty() {
        return Ok(vec![ExpandedScenario {
            name: scenario.name.clone(),
            tags: sorted_tags(tags),
            background: background.to_vec(),
            steps: scenario.steps.clone(),
            line: scenario.position.line,
            example_row_line: None,
            shared_group,
        }]);
    }
    let mut expanded = Vec::new();
    for examples in &scenario.examples {
        let table = examples
            .table
            .as_ref()
            .ok_or_else(|| CommandError::new("INVALID_FEATURE", "Examples without a data table"))?;
        let rows = table.rows.as_slice();
        if rows.len() < 2 {
            return Err(CommandError::new(
                "INVALID_FEATURE",
                "Examples must have a header and at least one row",
            ));
        }
        let headers = &rows[0];
        for (index, row) in rows.iter().enumerate().skip(1) {
            if row.len() != headers.len() {
                return Err(CommandError::new(
                    "INVALID_FEATURE",
                    "Examples row has a different width than its header",
                ));
            }
            let values: BTreeMap<&str, &str> = headers
                .iter()
                .map(String::as_str)
                .zip(row.iter().map(String::as_str))
                .collect();
            let mut example_tags = tags.clone();
            example_tags.extend(
                examples
                    .tags
                    .iter()
                    .map(|tag| normalize_tag(tag))
                    .collect::<Result<Vec<_>, _>>()?,
            );
            let steps = scenario
                .steps
                .iter()
                .map(|step| substitute_step(step, &values))
                .collect();
            expanded.push(ExpandedScenario {
                name: format!("{} [{}]", scenario.name, row.join(" | ")),
                tags: sorted_tags(example_tags),
                background: background.to_vec(),
                steps,
                line: scenario.position.line,
                example_row_line: Some(table.position.line + index),
                shared_group,
            });
        }
    }
    Ok(expanded)
}

/// Outline placeholders `<col>` in the step text, its DataTable cells and its DocString.
fn substitute_step(step: &Step, values: &BTreeMap<&str, &str>) -> Step {
    let apply = |text: &str| {
        let mut text = text.to_string();
        for (name, value) in values {
            text = text.replace(&format!("<{name}>"), value);
        }
        text
    };
    let mut step = step.clone();
    step.value = apply(&step.value);
    if let Some(docstring) = &step.docstring {
        step.docstring = Some(apply(docstring));
    }
    if let Some(table) = &mut step.table {
        for row in &mut table.rows {
            for cell in row.iter_mut() {
                *cell = apply(cell);
            }
        }
    }
    step
}

fn sorted_tags(mut tags: Vec<String>) -> Vec<String> {
    tags.sort();
    tags.dedup();
    tags
}

fn resolve_url(base_url: Option<&Url>, value: &str) -> Result<String, CommandError> {
    if let Ok(url) = Url::parse(value) {
        if matches!(url.scheme(), "http" | "https") {
            return Ok(value.to_string());
        }
        return Err(CommandError::invalid_argument("URL must use http or https"));
    }
    let Some(base) = base_url else {
        return Err(CommandError::new(
            "MISSING_BASE_URL",
            "a relative URL requires --base-url",
        ));
    };
    base.join(value)
        .map(|url| url.to_string())
        .map_err(|error| CommandError::invalid_argument(format!("invalid URL: {error}")))
}

pub fn json_report(feature: &str, path: &str, scenarios: &[ScenarioResult]) -> Value {
    let passed = scenarios
        .iter()
        .filter(|scenario| scenario.passed())
        .count();
    let steps = scenarios
        .iter()
        .map(|scenario| scenario.steps.iter().filter(|step| step.reported()).count())
        .sum::<usize>();
    let skipped = scenarios.iter().filter(|s| s.not_run.is_some()).count();
    let failed = scenarios.len() - passed - skipped;
    let flaky = scenarios
        .iter()
        .filter(|s| scenario_status(s) == "flaky")
        .count();
    json!({
        "feature": feature,
        "path": path,
        "status": if failed == 0 && skipped == 0 { "passed" } else { "failed" },
        "summary": {
            "scenarios": scenarios.len(),
            "passed": passed,
            "failed": failed,
            "skipped": skipped,
            "flaky": flaky,
            "steps": steps
        },
        "scenarios": scenarios.iter().map(|scenario| {
            let mut entry = json!({
            "name": scenario.name,
            "tags": scenario.tags,
            "status": if scenario.not_run.is_some() { "skipped" } else if scenario.passed() { "passed" } else { "failed" },
            "durationMs": scenario.duration_ms,
            "error": scenario.error,
            "steps": scenario.steps.iter().filter(|step| step.reported()).map(|step| {
                let mut entry = json!({
                    "keyword": step.keyword,
                    "text": step.text,
                    "status": step.status,
                    "durationMs": step.duration_ms,
                    "error": step.error
                });
                if let [definition] = step.definitions.as_slice() {
                    entry["definition"] = json!(definition);
                }
                if let Some(code) = &step.code {
                    entry["code"] = json!(code);
                }
                if let Some(details) = &step.details {
                    entry["details"] = details.clone();
                }
                entry
            }).collect::<Vec<_>>()
            });
            // Spec 044-B: why it failed, retries and the evidence report.
            if let Some((failure, _)) = scenario_failure(scenario) {
                entry["failure"] = json!(failure.as_str());
            }
            if scenario_status(scenario) == "flaky" {
                entry["flaky"] = json!(true);
            }
            if !scenario.attempts.is_empty() {
                entry["attempts"] = json!(scenario.attempts.iter().map(|a| {
                    let mut attempt = json!({
                        "failure": a.failure.as_str(), "error": a.message, "durationMs": a.duration_ms,
                    });
                    // Spec 044-C: the failed attempt's own evidence report.
                    if let Some(evidence) = &a.evidence {
                        attempt["evidence"] = evidence.clone();
                    }
                    attempt
                }).collect::<Vec<_>>());
            }
            if let Some(reason) = &scenario.not_run {
                entry["notRun"] = json!(reason);
            }
            if let Some(evidence) = &scenario.evidence {
                entry["evidence"] = evidence.clone();
            }
            if let Some(engine) = &scenario.engine {
                entry["engine"] = engine.clone();
            }
            entry
        }).collect::<Vec<_>>()
    })
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn junit_report(feature: &str, scenarios: &[ScenarioResult]) -> String {
    let (failures, errors, skipped) = crate::gherkin_ci::junit_counts(scenarios);
    let total_time = scenarios
        .iter()
        .map(|scenario| scenario.duration_ms as f64 / 1000.0)
        .sum::<f64>();
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(&format!(
        "<testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" errors=\"{errors}\" skipped=\"{skipped}\" time=\"{total_time:.3}\">\n",
        xml_escape(feature),
        scenarios.len(),
        failures
    ));
    for scenario in scenarios {
        let time = scenario.duration_ms as f64 / 1000.0;
        xml.push_str(&format!(
            "  <testcase classname=\"{}\" name=\"{}\" time=\"{time:.3}\">\n",
            xml_escape(feature),
            xml_escape(&scenario.name)
        ));
        if !scenario.tags.is_empty()
            || scenario.engine.is_some()
            || scenario.steps.iter().any(StepResult::reported)
        {
            xml.push_str("    <properties>\n");
            for (name, field) in [
                ("nautaz.engine", "name"),
                ("nautaz.engine.version", "version"),
                ("nautaz.engine.build", "build"),
            ] {
                if let Some(value) = scenario.engine.as_ref().and_then(|it| it[field].as_str()) {
                    xml.push_str(&format!(
                        "      <property name=\"{name}\" value=\"{}\"/>\n",
                        xml_escape(value)
                    ));
                }
            }
            for tag in &scenario.tags {
                xml.push_str(&format!(
                    "      <property name=\"tag\" value=\"{}\"/>\n",
                    xml_escape(tag)
                ));
            }
            for (index, step) in scenario
                .steps
                .iter()
                .filter(|step| step.reported())
                .enumerate()
            {
                xml.push_str(&format!(
                    "      <property name=\"step.{index}\" value=\"{} {}: {} ({} ms)\"/>\n",
                    xml_escape(&step.keyword),
                    xml_escape(&step.text),
                    xml_escape(&step.status),
                    step.duration_ms
                ));
            }
            xml.push_str("    </properties>\n");
        }
        let mut output = String::new();
        for step in scenario.steps.iter().filter(|step| step.reported()) {
            output.push_str(&format!(
                "{} {}: {} ({})\n",
                step.keyword, step.text, step.status, step.duration_ms
            ));
            if let Some(error) = &step.error {
                output.push_str(&format!("  error: {error}\n"));
            }
        }
        if !output.is_empty() {
            xml.push_str(&format!(
                "    <system-out>{}</system-out>\n",
                xml_escape(&output)
            ));
        }
        // Spec 044-B: failure class, skipped and Surefire retries.
        xml.push_str(&crate::gherkin_ci::junit_outcome(scenario));
        xml.push_str("  </testcase>\n");
    }
    xml.push_str("</testsuite>\n");
    xml
}

fn redact_report(report: &mut RunReport, secrets: &SecretStore) {
    report.feature = secrets.redact(&report.feature);
    for scenario in &mut report.scenarios {
        scenario.name = secrets.redact(&scenario.name);
        scenario.tags = scenario
            .tags
            .iter()
            .map(|tag| secrets.redact(tag))
            .collect();
        if let Some(error) = &scenario.error {
            scenario.error = Some(secrets.redact(error));
        }
        for step in &mut scenario.steps {
            step.text = secrets.redact(&step.text);
            if let Some(error) = &step.error {
                step.error = Some(secrets.redact(error));
            }
            if let Some(details) = &step.details {
                step.details = Some(secrets.redact_value(details));
            }
            for (_, capture) in &mut step.captures {
                capture.value = secrets.redact(&capture.value);
            }
        }
    }
}

pub fn human_summary(report: &RunReport) -> String {
    let mut output = format!("Feature: {}\n  {}\n", report.feature, report.path);
    for scenario in &report.scenarios {
        let label = match scenario_status(scenario) {
            "passed" => "PASS".to_string(),
            "flaky" => format!("FLAKY (passed after {} retries)", scenario.attempts.len()),
            "skipped" => "SKIP (not run)".to_string(),
            other => format!("FAIL ({other})"),
        };
        output.push_str(&format!(
            "  {label} {} ({} ms)\n",
            scenario.name, scenario.duration_ms
        ));
        for step in scenario.steps.iter().filter(|step| step.reported()) {
            output.push_str(&format!(
                "    {} {} {} ({} ms)\n",
                if step.error.is_none() { "PASS" } else { "FAIL" },
                step.keyword,
                step.text,
                step.duration_ms
            ));
            if let Some(error) = &step.error {
                output.push_str(&format!("      {error}\n"));
            }
        }
        if let Some(error) = &scenario.error {
            output.push_str(&format!("    ERROR {error}\n"));
        }
    }
    output.push_str(&format!(
        "Summary: {} scenarios, {} passed, {} failed, {} skipped, {} ms\n",
        report.scenarios.len(),
        report.passed_scenarios(),
        report.failed_scenarios(),
        report.skipped_scenarios(),
        report.duration_ms
    ));
    output
}

/// One step resolved against the registry before anything runs.
struct Prepared<'a> {
    step: &'a Step,
    resolved: Result<Resolved, CommandError>,
    /// `id/lang` of every definition the text matched (for messages, even when ambiguous).
    definitions: Vec<String>,
}

fn definition_key(id: &str, lang: &str) -> String {
    format!("{id}/{lang}")
}

/// Resolve a step against the built-in registry (tests).
#[cfg(test)]
fn prepare(step: &Step) -> Prepared<'_> {
    prepare_with(step, registry())
}

/// Resolve a step: registry match, typed parameters, declared argument.
fn prepare_with<'a>(step: &'a Step, registry: Result<&Registry, CommandError>) -> Prepared<'a> {
    let argument = StepArgument::from_step(step);
    let (resolved, definitions) = match registry {
        Ok(registry) => {
            let definitions = registry
                .matching(&step.value)
                .into_iter()
                .map(|index| {
                    let def = registry.defs[index];
                    definition_key(def.id, def.lang.as_str())
                })
                .collect();
            (
                registry.resolve(&step.value, argument.as_ref()),
                definitions,
            )
        }
        Err(error) => (Err(error), Vec::new()),
    };
    Prepared {
        step,
        resolved,
        definitions,
    }
}

/// Which roles an element step accepts for a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Roles<'a> {
    Exact(&'a str),
    /// textbox, searchbox, combobox, spinbutton.
    Field,
    Checkable,
    Choice,
    /// Any role; several matches narrow to the interactive ones.
    Any,
}

impl Roles<'_> {
    fn accepts(self, role: &str) -> bool {
        match self {
            Self::Exact(wanted) => role == wanted,
            Self::Field => matches!(role, "textbox" | "searchbox" | "combobox" | "spinbutton"),
            Self::Checkable => matches!(
                role,
                "checkbox" | "radio" | "switch" | "menuitemcheckbox" | "menuitemradio"
            ),
            Self::Choice => matches!(role, "combobox" | "listbox"),
            Self::Any => true,
        }
    }
    fn label(self) -> String {
        match self {
            Self::Exact(role) => role.to_string(),
            Self::Field => "field".into(),
            Self::Checkable => "checkbox".into(),
            Self::Choice => "select".into(),
            Self::Any => "element".into(),
        }
    }
}

/// Candidate list of an element error: `{ref, role, name}`.
fn candidates(matches: &[Value]) -> Value {
    Value::Array(
        matches
            .iter()
            .take(MAX_ELEMENT_CANDIDATES)
            .map(|found| json!({"ref": found["ref"], "role": found["role"], "name": found["name"]}))
            .collect(),
    )
}

/// Spec 031 R2: the space of a `@shared-space` Rule while its scenarios run.
struct SharedSpace {
    group: usize,
    space: Option<String>,
    /// `None` until the first scenario ran the Background; then whether it passed.
    ready: Option<bool>,
}

struct Runner {
    /// Built-in steps plus the `--steps` aliases (spec 031 R1).
    registry: &'static Registry,
    socket: std::path::PathBuf,
    base_url: Option<Url>,
    secrets: SecretStore,
    allow_console_errors: Vec<String>,
    /// Spec 031 R3: element lookup, `expect` and load waits.
    step_timeout_ms: u64,
    /// Spec 044-B: the space running now, for the signal watcher's `cancel`.
    current_space: std::sync::Arc<Mutex<Option<String>>>,
    /// Spec 044-B: `--evidence` with the report locale.
    evidence: Option<Option<String>>,
    /// Spec 044-C: the project cell's viewport, over the feature's own size.
    viewport: Option<(u32, u32)>,
    /// Spec 052 (C12): `--allow-credentials` (the user's consent for this run).
    allow_credentials: bool,
    /// Spec 053 (H10): `--ci`: no person, «a person …» fails at once.
    ci: bool,
    /// Spec 056 (M03): `--engine`.
    engine: Option<EngineName>,
    /// Spec 056 (M07): the engine of the last space opened.
    space_engine: Mutex<Option<Value>>,
    /// Spec 057: the daemon could not be reached before the first scenario (the whole
    /// connect budget was spent), so opening a space does not wait for it again.
    unreachable: Option<CommandError>,
}

/// Spec 053 (H10): `--ci` has no person to hand the page to.
fn handoff_no_person(reason: &str) -> CommandError {
    CommandError::new(
        "HANDOFF_NO_PERSON",
        format!("this step needs a person ({reason}) and --ci runs without one"),
    )
    .with_details(json!({"reason": reason}))
}

impl Runner {
    fn call(&self, method: &str, params: Value) -> Result<Value, CommandError> {
        let id = format!("gherkin-{}-{}", std::process::id(), method);
        daemon_call(&self.socket, method, &params, &id)
    }

    /// Whether some scenario gets as far as opening a space (all its steps resolve).
    fn needs_daemon(&self, scenarios: &[ExpandedScenario]) -> bool {
        scenarios.iter().any(|scenario| {
            scenario
                .background
                .iter()
                .chain(&scenario.steps)
                .all(|step| prepare_with(step, Ok(self.registry)).resolved.is_ok())
        })
    }

    /// Spec 057 (N05): `ENGINE_NOT_INSTALLED` when the daemon has no engine, or the
    /// connection error when there is no daemon. Any other reply lets the run go on: the
    /// scenarios report what fails, as always.
    fn check_engine(&self) -> Result<(), CommandError> {
        match self.call("capabilities", Value::Null) {
            Ok(capabilities) if crate::client::says_no_engine(&capabilities) => {
                Err(nautaz_protocol::engine_not_installed())
            }
            Err(error) if error.code == "SOCKET_CONNECT" => Err(error),
            _ => Ok(()),
        }
    }

    fn create_space(&self, width: u32, height: u32) -> Result<String, CommandError> {
        if let Some(error) = &self.unreachable {
            return Err(error.clone());
        }
        let mut params = json!({"viewport": {"width": width, "height": height}});
        if let Some(engine) = self.engine {
            params["engine"] = json!(engine);
        }
        for attempt in 0..40 {
            match self.call("space.create", params.clone()) {
                Ok(created) => {
                    let space = created
                        .get("space")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| {
                            CommandError::new("GHERKIN_DAEMON", "space.create returned no space")
                        })?;
                    if let Ok(mut current) = self.current_space.lock() {
                        *current = Some(space.clone());
                    }
                    if let Ok(mut engine) = self.space_engine.lock() {
                        *engine = created["engine"].is_string().then(|| {
                            json!({
                                "name": created["engine"],
                                "version": created["engineVersion"],
                                "build": created["engineBuild"],
                                "source": created["engineSource"],
                            })
                        });
                    }
                    // Spec 052 (C10, C12): the user's consent for this run (`--allow-credentials`).
                    if self.allow_credentials {
                        self.call("policy", json!({"space": space, "credentials": "allow"}))?;
                    }
                    if self.evidence.is_some() {
                        // The report is evidence: without it the run still counts.
                        if let Err(error) = self.call(
                            "evidence",
                            json!({"space": space, "action": "start", "captureFrames": true}),
                        ) {
                            eprintln!("evidence start {space}: {}: {}", error.code, error.message);
                        }
                    }
                    return Ok(space);
                }
                Err(error)
                    if attempt < 39 && error.message.contains("Maximum 8 live/closing spaces") =>
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(error) => return Err(error),
            }
        }
        Err(CommandError::new(
            "GHERKIN_DAEMON",
            "could not create a clean space",
        ))
    }

    fn run_scenario(
        &self,
        scenario: &ExpandedScenario,
        mut shared: Option<&mut SharedSpace>,
    ) -> Result<ScenarioResult, CommandError> {
        let started = Instant::now();
        let all: Vec<&Step> = scenario
            .background
            .iter()
            .chain(scenario.steps.iter())
            .collect();
        let prepared: Vec<Prepared> = all
            .iter()
            .map(|step| prepare_with(step, Ok(self.registry)))
            .collect();
        let mut steps: Vec<StepResult> = Vec::new();
        let mut error = None;
        let mut evidence = None;
        // Spec 031 R2: the shared Background failed in an earlier scenario of the Rule.
        if let Some(group) = shared.as_deref()
            && group.ready == Some(false)
        {
            for (index, item) in prepared.iter().enumerate() {
                let mut result = StepResult::new(item.step, "skipped");
                result.definitions = item.definitions.clone();
                if index == 0 {
                    self.fail(
                        &mut result,
                        &CommandError::new(
                            "SHARED_BACKGROUND_FAILED",
                            "the Background of this @shared-space Rule failed in an earlier scenario",
                        ),
                    );
                }
                steps.push(result);
            }
            return Ok(ScenarioResult {
                name: self.secrets.redact(&scenario.name),
                tags: scenario.tags.clone(),
                steps,
                duration_ms: started.elapsed().as_millis() as u64,
                error: None,
                ..Default::default()
            });
        }
        // Load errors (unknown, ambiguous, bad parameter or argument) fail the scenario
        // before a space is created: nothing runs.
        if let Some(bad) = prepared.iter().position(|item| item.resolved.is_err()) {
            if let Some(group) = shared.as_deref_mut()
                && group.ready.is_none()
            {
                group.ready = Some(false);
            }
            for (index, item) in prepared.iter().enumerate() {
                let mut result = StepResult::new(item.step, "skipped");
                result.definitions = item.definitions.clone();
                if let Ok(resolved) = &item.resolved {
                    result.captures = resolved.captures.clone();
                }
                if index == bad
                    && let Err(step_error) = &item.resolved
                {
                    self.fail(&mut result, step_error);
                }
                steps.push(result);
            }
            return Ok(ScenarioResult {
                name: self.secrets.redact(&scenario.name),
                tags: scenario.tags.clone(),
                steps,
                duration_ms: started.elapsed().as_millis() as u64,
                error: None,
                ..Default::default()
            });
        }
        let space = match shared.as_deref_mut() {
            Some(SharedSpace {
                space: Some(space), ..
            }) => space.clone(),
            Some(group) => {
                let viewport = self
                    .viewport
                    .unwrap_or_else(|| scenario_viewport(&prepared));
                let space = self.create_space(viewport.0, viewport.1)?;
                group.space = Some(space.clone());
                space
            }
            None => {
                let viewport = self
                    .viewport
                    .unwrap_or_else(|| scenario_viewport(&prepared));
                self.create_space(viewport.0, viewport.1)?
            }
        };
        for item in &prepared {
            let mut result = StepResult::new(item.step, "skipped");
            result.definitions = item.definitions.clone();
            let Ok(resolved) = &item.resolved else {
                unreachable!("load errors handled above")
            };
            result.captures = resolved.captures.clone();
            if error.is_none() {
                let step_started = Instant::now();
                // Spec 044-B: SIGINT/SIGTERM stop the run at the next step.
                let outcome = if nautaz_runtime::signals::termination_requested() {
                    Err(CommandError::new(
                        "CANCELLED",
                        "the runner received a termination signal",
                    ))
                } else {
                    self.execute_step(&space, &resolved.action)
                };
                match outcome {
                    Ok(()) => result.status = "passed".into(),
                    Err(step_error) => self.fail(&mut result, &step_error),
                }
                result.duration_ms = step_started.elapsed().as_millis() as u64;
                error = result.error.clone();
            }
            steps.push(result);
        }
        match shared {
            // The first scenario of the group ran the Background: record whether it passed.
            Some(group) => {
                if group.ready.is_none() {
                    let background = scenario.background.len();
                    group.ready = Some(
                        steps[..background]
                            .iter()
                            .all(|step| step.status == "passed"),
                    );
                }
            }
            None => {
                evidence = self.export_evidence(&space);
                if let Err(message) = self.close_space(&space) {
                    error.get_or_insert(message);
                }
            }
        }
        let steps_failed = steps.iter().any(|step| step.error.is_some());
        let error = if steps_failed { None } else { error };
        Ok(ScenarioResult {
            name: self.secrets.redact(&scenario.name),
            tags: scenario.tags.clone(),
            steps,
            duration_ms: started.elapsed().as_millis() as u64,
            error_code: error.as_ref().map(|_| "GHERKIN_DAEMON".to_string()),
            error,
            evidence,
            engine: self
                .space_engine
                .lock()
                .ok()
                .and_then(|engine| engine.clone()),
            ..Default::default()
        })
    }

    /// Spec 044-B: `--evidence`: export the space's evidence and portable report.
    fn export_evidence(&self, space: &str) -> Option<Value> {
        let locale = self.evidence.as_ref()?;
        let _ = self.call("evidence", json!({"space": space, "action": "stop"}));
        // The plain export writes timeline.json and the report (English); a report option
        // (the locale) rewrites only the report.
        let plain = self.call("evidence", json!({"space": space, "action": "export"}));
        let mut result = match plain {
            Ok(result) => result,
            Err(error) => {
                eprintln!("evidence export {space}: {}: {}", error.code, error.message);
                return None;
            }
        };
        if let Some(locale) = locale {
            match self.call(
                "evidence",
                json!({"space": space, "action": "export", "locale": locale}),
            ) {
                Ok(localized) => result["report"] = localized["report"].clone(),
                Err(error) => {
                    eprintln!("evidence export {space}: {}: {}", error.code, error.message)
                }
            }
        }
        Some(json!({
            "dir": result["dir"],
            "timeline": result["timeline"],
            "report": result["report"]["path"],
            "ctrf": result["report"]["ctrf"],
        }))
    }

    /// Close a space; the error message is redacted.
    fn close_space(&self, space: &str) -> Result<(), String> {
        if let Ok(mut current) = self.current_space.lock()
            && current.as_deref() == Some(space)
        {
            *current = None;
        }
        self.call("space.close", json!({"space": space}))
            .map(|_| ())
            .map_err(|close_error| {
                self.secrets.redact(&format!(
                    "space.close {}: {}: {}",
                    space, close_error.code, close_error.message
                ))
            })
    }

    /// Mark a step failed with `line N: CODE: message` and redacted details.
    fn fail(&self, result: &mut StepResult, error: &CommandError) {
        result.status = "failed".into();
        result.code = Some(error.code.clone());
        result.error = Some(self.secrets.redact(&format!(
            "line {}: {}: {}",
            result.line, error.code, error.message
        )));
        result.details = error
            .details
            .as_ref()
            .map(|details| self.secrets.redact_value(details));
    }

    /// `find` with a role+name or name-only locator (visible matches only).
    fn find(&self, space: &str, locator: Value, limit: u32) -> Result<Vec<Value>, CommandError> {
        let result = self.call(
            "find",
            json!({"space": space, "locator": locator, "limit": limit}),
        )?;
        Ok(result
            .get("matches")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// Spec 025 D6: one path for every element step. `find` by accessible name (and role
    /// when the step names one), retried until the element appears or `STEP_TIMEOUT_MS`
    /// passes. Returns a ref in identity mode (no `revision`): mutations elsewhere in the
    /// page between locating and acting never cause `STALE_REFERENCE`.
    fn locate(&self, space: &str, roles: Roles, name: &str) -> Result<String, CommandError> {
        let locator = match roles {
            Roles::Exact(role) => json!({"role": role, "name": name}),
            _ => json!({"name": name}),
        };
        let deadline = Instant::now() + Duration::from_millis(self.step_timeout_ms);
        loop {
            let found: Vec<Value> = self
                .find(space, locator.clone(), 50)?
                .into_iter()
                .filter(|found| roles.accepts(found["role"].as_str().unwrap_or("")))
                .collect();
            let chosen: Vec<&Value> = if found.len() > 1 && roles == Roles::Any {
                found
                    .iter()
                    .filter(|found| is_interactive_role(found["role"].as_str().unwrap_or("")))
                    .collect()
            } else {
                found.iter().collect()
            };
            match chosen.as_slice() {
                [one] => {
                    return one["ref"]
                        .as_str()
                        .map(str::to_string)
                        .ok_or_else(|| CommandError::new("ELEMENT_NOT_FOUND", "match has no ref"));
                }
                [] if found.is_empty() => {}
                _ => {
                    return Err(CommandError::new(
                        "AMBIGUOUS_ELEMENT",
                        format!(
                            "{} {name:?} matched {} elements",
                            roles.label(),
                            found.len()
                        ),
                    )
                    .with_details(json!({"candidates": candidates(&found)})));
                }
            }
            if Instant::now() >= deadline {
                let near = self
                    .find(
                        space,
                        json!({"name": name, "exact": false}),
                        MAX_ELEMENT_CANDIDATES as u32,
                    )
                    .unwrap_or_default();
                return Err(CommandError::new(
                    "ELEMENT_NOT_FOUND",
                    format!(
                        "{} {name:?} was not found within {} ms",
                        roles.label(),
                        self.step_timeout_ms
                    ),
                )
                .with_details(json!({"candidates": candidates(&near)})));
            }
            std::thread::sleep(Duration::from_millis(LOCATE_POLL_MS));
        }
    }

    /// `expect` with the step timeout; `EXPECT_FAILED` keeps `expected`/`actual` details.
    fn expect(&self, space: &str, assertion: Value, not: bool) -> Result<Value, CommandError> {
        self.expect_within(
            json!({"space": space, "assert": assertion, "not": not}),
            self.step_timeout_ms,
        )
    }

    /// Spec 031 R3: `expect` accepts at most `MAX_TIMEOUT_MS` per call; a longer step
    /// timeout is split into slices and only the last `EXPECT_FAILED` is reported.
    fn expect_within(&self, mut params: Value, timeout_ms: u64) -> Result<Value, CommandError> {
        let slices = timeout_slices(timeout_ms);
        let last = slices.len() - 1;
        for (index, slice) in slices.into_iter().enumerate() {
            params["timeoutMs"] = json!(slice);
            match self.call("expect", params.clone()) {
                Err(error) if error.code == "EXPECT_FAILED" && index < last => continue,
                other => return other,
            }
        }
        unreachable!("timeout_slices is never empty")
    }

    fn checked(
        &self,
        space: &str,
        reference: &str,
        state: ElementState,
        timeout: u64,
    ) -> Result<bool, CommandError> {
        let result = self.expect_within(
            json!({"space": space, "assert": {"kind": "state", "state": state.as_str(),
                   "locator": {"ref": reference}}}),
            timeout,
        );
        match result {
            Ok(_) => Ok(true),
            Err(error) if error.code == "EXPECT_FAILED" && timeout == 0 => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn fill_value(&self, space: &str, field: &str, value: &str) -> Result<(), CommandError> {
        let reference = self.locate(space, Roles::Field, field)?;
        self.call(
            "fill",
            json!({"space": space, "ref": reference, "text": value}),
        )?;
        Ok(())
    }

    fn execute_step(&self, space: &str, action: &StepAction) -> Result<(), CommandError> {
        match action {
            StepAction::CleanSpace { width, height } => {
                self.call(
                    "viewport",
                    json!({"space": space, "viewport": {"width": width, "height": height}}),
                )?;
            }
            StepAction::Fixture { path } => {
                let base = self.base_url.as_ref().ok_or_else(|| {
                    CommandError::new("MISSING_BASE_URL", "fixture step requires --base-url")
                })?;
                let url = base.join(path).map_err(|error| {
                    CommandError::invalid_argument(format!("invalid fixture path: {error}"))
                })?;
                self.call("navigate", json!({"space": space, "url": url.to_string()}))?;
                self.wait_condition(space, json!({"kind": "load"}), self.step_timeout_ms)?;
            }
            StepAction::Navigate { url } => {
                let url = resolve_url(self.base_url.as_ref(), url)?;
                self.call("navigate", json!({"space": space, "url": url}))?;
                self.wait_condition(space, json!({"kind": "load"}), self.step_timeout_ms)?;
            }
            StepAction::Fill { field, value } => self.fill_value(space, field, value)?,
            StepAction::FillSecret { field, secret } => {
                let value = self.secrets.resolve(secret)?;
                self.fill_value(space, field, &value)?;
            }
            StepAction::FormFill { rows } => {
                for row in rows {
                    let value = match &row.value {
                        FormValue::Text(text) => text.clone(),
                        FormValue::Secret(name) => self.secrets.resolve(name)?,
                    };
                    self.fill_value(space, &row.field, &value)?;
                }
            }
            StepAction::ClickButton { name } => self.click(space, Roles::Exact("button"), name)?,
            StepAction::ClickRole { role, name } => self.click(space, Roles::Exact(role), name)?,
            StepAction::Click { name } => self.click(space, Roles::Any, name)?,
            StepAction::Type { text } => {
                self.call("type", json!({"space": space, "text": text}))?;
            }
            StepAction::TypeDoc { text } => {
                // `type` refuses control characters: each new line is an Enter key press.
                for (index, line) in text.split('\n').enumerate() {
                    if index > 0 {
                        self.call("press", json!({"space": space, "key": "Enter"}))?;
                    }
                    if !line.is_empty() {
                        self.call("type", json!({"space": space, "text": line}))?;
                    }
                }
            }
            StepAction::Press { key } => {
                self.call("press", json!({"space": space, "key": key}))?;
            }
            StepAction::See { text } => {
                self.expect(space, json!({"kind": "text", "text": text}), false)?;
            }
            StepAction::NotSee { text } => {
                self.expect(space, json!({"kind": "text", "text": text}), true)?;
            }
            StepAction::UrlContains { text } => {
                self.expect(
                    space,
                    json!({"kind": "url", "url": text, "match": "contains"}),
                    false,
                )?;
            }
            StepAction::UrlIs { url } => {
                let url = resolve_url(self.base_url.as_ref(), url).unwrap_or_else(|_| url.clone());
                self.expect(
                    space,
                    json!({"kind": "url", "url": url, "match": "equals"}),
                    false,
                )?;
            }
            StepAction::TitleIs { title } => {
                self.expect(
                    space,
                    json!({"kind": "title", "title": title, "match": "equals"}),
                    false,
                )?;
            }
            StepAction::WaitElement { role, name } | StepAction::ExpectVisible { role, name } => {
                self.expect(
                    space,
                    json!({"kind": "state", "state": "visible", "locator": {"role": role, "name": name}}),
                    false,
                )?;
            }
            StepAction::ExpectState { role, name, state } => {
                self.expect(
                    space,
                    json!({"kind": "state", "state": state.as_str(), "locator": {"role": role, "name": name}}),
                    false,
                )?;
            }
            StepAction::ExpectValue { field, value } => {
                let reference = self.locate(space, Roles::Field, field)?;
                self.expect(
                    space,
                    json!({"kind": "value", "value": value, "match": "exact", "locator": {"ref": reference}}),
                    false,
                )?;
            }
            StepAction::ExpectCount { count, role } => {
                self.expect(
                    space,
                    json!({"kind": "count", "equals": count, "locator": {"role": role}}),
                    false,
                )?;
            }
            StepAction::SeeRows { rows } => {
                for cells in rows {
                    self.expect(
                        space,
                        json!({"kind": "count", "min": 1,
                               "locator": {"role": "row", "name": cells.join(" "), "exact": false}}),
                        false,
                    )?;
                }
            }
            StepAction::Select { option, field } => {
                let reference = self.locate(space, Roles::Choice, field)?;
                self.call(
                    "select",
                    json!({"space": space, "ref": reference, "label": option}),
                )?;
            }
            StepAction::Check { name } | StepAction::Uncheck { name } => {
                let wanted = if matches!(action, StepAction::Check { .. }) {
                    ElementState::Checked
                } else {
                    ElementState::Unchecked
                };
                let reference = self.locate(space, Roles::Checkable, name)?;
                // Idempotent: click only when the state differs (there is no `check` command).
                if !self.checked(space, &reference, wanted, 0)? {
                    self.call("click", json!({"space": space, "ref": reference}))?;
                    self.checked(space, &reference, wanted, self.step_timeout_ms)?;
                }
            }
            StepAction::Hover { name } => {
                let reference = self.locate(space, Roles::Any, name)?;
                self.call("hover", json!({"space": space, "ref": reference}))?;
            }
            StepAction::Drag { from, to } => {
                let from = self.locate(space, Roles::Any, from)?;
                let to = self.locate(space, Roles::Any, to)?;
                self.call(
                    "drag",
                    json!({"space": space, "from": {"ref": from}, "to": {"ref": to}}),
                )?;
            }
            StepAction::Upload { file, field } => {
                let reference = self.locate(space, Roles::Any, field)?;
                self.call("upload", json!({"space": space, "files": [file]}))?;
                self.call("click", json!({"space": space, "ref": reference}))?;
            }
            // Spec 053 (H10): request a handoff and wait for the person to return it
            // (the window's «Devolver al agente» or `nautaz cli handoff … return`).
            StepAction::Handoff { reason } => {
                if self.ci {
                    return Err(handoff_no_person(reason));
                }
                self.call(
                    "handoff",
                    json!({"space": space, "action": "request", "reason": reason}),
                )?;
                self.call(
                    "wait",
                    json!({"space": space, "condition": {"kind": "handoff"},
                           "timeoutMs": nautaz_protocol::MAX_HANDOFF_WAIT_MS}),
                )?;
            }
            StepAction::Login { credential } => {
                self.call("login", json!({"space": space, "credential": credential}))
                    .map_err(credentials_hint)?;
            }
            StepAction::FillCredential {
                field,
                credential,
                value,
            } => {
                let reference = self.locate(space, Roles::Field, field)?;
                self.call(
                    "fill",
                    json!({"space": space, "ref": reference, "credential": credential, "field": value}),
                )
                .map_err(credentials_hint)?;
            }
            StepAction::RunPlan { params } => {
                let mut params = plan_with_secrets(params, &self.secrets)?;
                params.insert("space".into(), json!(space));
                let result = self.call("plan", Value::Object(params))?;
                if result.get("completed").and_then(Value::as_bool) != Some(true) {
                    let plan_error = result.get("planError").cloned().unwrap_or(Value::Null);
                    let reason = match (&plan_error["code"], &plan_error["message"]) {
                        (Value::String(code), Value::String(message)) => {
                            format!("{code}: {message}")
                        }
                        _ => format!("{} failed step(s)", result["failedSteps"]),
                    };
                    return Err(CommandError::new(
                        "PLAN_FAILED",
                        format!("the plan did not complete: {reason}"),
                    )
                    .with_details(json!({
                        "stoppedAt": result["stoppedAt"],
                        "failedSteps": result["failedSteps"],
                        "planError": plan_error,
                    })));
                }
            }
            StepAction::WaitMs { ms } => {
                std::thread::sleep(Duration::from_millis(*ms));
            }
            StepAction::Alias { steps, .. } => {
                for (number, step) in steps.iter().enumerate() {
                    self.execute_step(space, &step.action)
                        .map_err(|error| CommandError {
                            message: format!(
                                "alias step {} ({:?}): {}",
                                number + 1,
                                step.text,
                                error.message
                            ),
                            ..error
                        })?;
                }
            }
            StepAction::Capture => {
                self.call("screenshot", json!({"space": space, "mode": "viewport"}))?;
            }
            StepAction::NoConsoleErrors => {
                let result = self.call(
                    "console",
                    json!({"space": space, "level": "error", "limit": 500}),
                )?;
                let mut unexpected = Vec::new();
                for record in result
                    .get("records")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let message = record.get("message").and_then(Value::as_str).unwrap_or("");
                    if !self
                        .allow_console_errors
                        .iter()
                        .any(|allowed| message.contains(allowed))
                    {
                        unexpected.push(message.to_string());
                    }
                }
                if !unexpected.is_empty() {
                    return Err(CommandError::new(
                        "JAVASCRIPT_ERROR",
                        self.secrets.redact(&format!(
                            "{} unexpected console error(s); first: {}",
                            unexpected.len(),
                            unexpected[0]
                        )),
                    ));
                }
            }
        }
        Ok(())
    }

    fn click(&self, space: &str, roles: Roles, name: &str) -> Result<(), CommandError> {
        let reference = self.locate(space, roles, name)?;
        self.call("click", json!({"space": space, "ref": reference}))?;
        Ok(())
    }

    fn wait_condition(
        &self,
        space: &str,
        condition: Value,
        timeout_ms: u64,
    ) -> Result<(), CommandError> {
        let slices = timeout_slices(timeout_ms);
        let last = slices.len() - 1;
        for (index, slice) in slices.into_iter().enumerate() {
            let result = self.call(
                "wait",
                json!({"space": space, "condition": condition, "timeoutMs": slice}),
            );
            match result {
                Ok(result) if result.get("matched").and_then(Value::as_bool) == Some(true) => {
                    return Ok(());
                }
                Ok(_) if index < last => {}
                Err(error) if error.code == "WAIT_TIMEOUT" && index < last => {}
                Ok(_) => return Err(CommandError::new("WAIT_TIMEOUT", "condition did not match")),
                Err(error) => return Err(error),
            }
        }
        unreachable!("timeout_slices is never empty")
    }
}

/// Spec 031 R2: close the space of a finished `@shared-space` group; a close error goes to
/// its last scenario when that one passed.
fn finish_shared(runner: &Runner, shared: Option<SharedSpace>, results: &mut [ScenarioResult]) {
    let Some(space) = shared.and_then(|group| group.space) else {
        return;
    };
    // Spec 044-B: one evidence session for the whole Rule, on its last scenario.
    let evidence = runner.export_evidence(&space);
    if let Some(last) = results.last_mut() {
        last.evidence = evidence;
    }
    if let Err(message) = runner.close_space(&space)
        && let Some(last) = results.last_mut()
        && last.passed()
    {
        last.error = Some(message);
        last.error_code = Some("GHERKIN_DAEMON".into());
    }
}

/// Spec 044-B: a scenario the daemon could not run at all (no space).
fn infrastructure_result(
    scenario: &ExpandedScenario,
    error: &CommandError,
    secrets: &SecretStore,
) -> ScenarioResult {
    ScenarioResult {
        name: secrets.redact(&scenario.name),
        tags: scenario.tags.clone(),
        error: Some(secrets.redact(&format!("{}: {}", error.code, error.message))),
        error_code: Some(error.code.clone()),
        ..Default::default()
    }
}

/// Spec 057 (N05): the `ENGINE_NOT_INSTALLED: …` line of a run that stopped before its
/// first scenario because the daemon has no browser engine.
pub(crate) fn engine_error(report: &RunReport) -> Option<&str> {
    let first = report.scenarios.first()?;
    (first.error_code.as_deref() == Some(ENGINE_NOT_INSTALLED))
        .then_some(first.error.as_deref())
        .flatten()
}

/// Spec 044-B: a scenario left out because the run stopped (cancel or infrastructure).
fn not_run_result(
    scenario: &ExpandedScenario,
    code: &str,
    secrets: &SecretStore,
) -> ScenarioResult {
    ScenarioResult {
        name: secrets.redact(&scenario.name),
        tags: scenario.tags.clone(),
        not_run: Some(code.to_string()),
        ..Default::default()
    }
}

/// Spec 044-B: the code that stops the run after this scenario, if any.
fn stop_code(result: &ScenarioResult) -> Option<String> {
    match scenario_failure(result) {
        Some((Failure::Cancelled, _)) => Some("CANCELLED".into()),
        Some((Failure::Infrastructure, _)) => Some(
            result
                .error_code
                .clone()
                .or_else(|| result.steps.iter().find_map(|s| s.code.clone()))
                .unwrap_or_else(|| "GHERKIN_DAEMON".into()),
        ),
        _ if nautaz_runtime::signals::termination_requested() => Some("CANCELLED".into()),
        _ => None,
    }
}

/// Spec 031 R4: the plan of a `plan.run` step with its `${secret_NAME}` variables resolved
/// from `--secret`/`NAUTAZ_SECRET_<NAME>` (the store then redacts them everywhere).
pub fn plan_with_secrets(
    params: &serde_json::Map<String, Value>,
    secrets: &SecretStore,
) -> Result<serde_json::Map<String, Value>, CommandError> {
    inject_plan_secrets(params, |name| secrets.resolve(name))
}

/// Spec 031 R3: per-call timeouts for a step timeout, each at most the protocol's
/// `MAX_TIMEOUT_MS` (`expect`/`wait` reject more). Never empty.
pub fn timeout_slices(total_ms: u64) -> Vec<u64> {
    let mut slices = Vec::new();
    let mut remaining = total_ms;
    loop {
        let slice = remaining.min(MAX_TIMEOUT_MS);
        slices.push(slice);
        remaining -= slice;
        if remaining == 0 {
            return slices;
        }
    }
}

/// Spec 052 (C10): name the runner's switch when the space's policy refused.
fn credentials_hint(error: CommandError) -> CommandError {
    if error.code != "POLICY_DENY" {
        return error;
    }
    let message = format!(
        "{} (run nautaz gherkin with --allow-credentials to let this run use the vault)",
        error.message
    );
    CommandError { message, ..error }
}

fn clean_space(action: &StepAction) -> Option<(u32, u32)> {
    match action {
        StepAction::CleanSpace { width, height } => Some((*width, *height)),
        StepAction::Alias { steps, .. } => steps.iter().find_map(|step| clean_space(&step.action)),
        _ => None,
    }
}

fn scenario_viewport(prepared: &[Prepared]) -> (u32, u32) {
    prepared
        .iter()
        .find_map(|item| {
            item.resolved
                .as_ref()
                .ok()
                .and_then(|resolved| clean_space(&resolved.action))
        })
        .unwrap_or((DEFAULT_VIEWPORT_WIDTH, DEFAULT_VIEWPORT_HEIGHT))
}

/// A loaded feature: parsed, expanded and filtered by tags.
struct Loaded {
    source: String,
    feature: Feature,
    language: String,
    scenarios: Vec<ExpandedScenario>,
}

/// The scenarios a tag filter selects. Spec 031 R2: in a `@shared-space` group only the
/// first selected scenario keeps the Background (it runs once, on the shared space).
fn select_scenarios(scenarios: Vec<ExpandedScenario>, filter: &TagFilter) -> Vec<ExpandedScenario> {
    let mut seen = std::collections::BTreeSet::new();
    scenarios
        .into_iter()
        .filter(|scenario| filter.matches(&scenario.tags))
        .map(|mut scenario| {
            if let Some(group) = scenario.shared_group
                && !seen.insert(group)
            {
                scenario.background.clear();
            }
            scenario
        })
        .collect()
}

fn load(options: &GherkinOptions) -> Result<Loaded, CommandError> {
    load_source(read_feature(&options.feature)?, &options.tags)
}

/// Spec 057 (N07, N08): what a feature needs and what is wrong with it, without running it.
#[derive(Debug, Default)]
pub(crate) struct Inspection {
    pub scenarios: usize,
    /// Line, code and message of every step that does not resolve.
    pub problems: Vec<(usize, String, String)>,
    /// Names only, as `NAUTAZ_SECRET_<name>` spells them.
    pub secrets: std::collections::BTreeSet<String>,
}

pub(crate) fn inspect_source(
    source: String,
    steps: Option<&Path>,
    tags: &[String],
) -> Result<Inspection, CommandError> {
    let registry = registry_for(steps)?;
    let loaded = load_source(source, tags)?;
    let mut found = Inspection {
        scenarios: loaded.scenarios.len(),
        ..Inspection::default()
    };
    for scenario in &loaded.scenarios {
        for step in scenario.background.iter().chain(scenario.steps.iter()) {
            match prepare_with(step, Ok(registry)).resolved {
                Ok(resolved) => secret_names(&resolved.action, &mut found.secrets),
                Err(error) => {
                    let problem = (step.position.line, error.code, error.message);
                    // A `Background` step is the same one in every scenario.
                    if !found.problems.contains(&problem) {
                        found.problems.push(problem);
                    }
                }
            }
        }
    }
    Ok(found)
}

fn secret_names(action: &StepAction, names: &mut std::collections::BTreeSet<String>) {
    match action {
        StepAction::FillSecret { secret, .. } => {
            names.insert(canonical_secret_name(secret));
        }
        StepAction::RunPlan { params } => names.extend(
            plan_secret_refs(params)
                .into_iter()
                .map(|(_, secret)| canonical_secret_name(&secret)),
        ),
        StepAction::Alias { steps, .. } => {
            for step in steps {
                secret_names(&step.action, names);
            }
        }
        _ => {}
    }
}

fn load_source(source: String, tags: &[String]) -> Result<Loaded, CommandError> {
    let (feature, language) = parse_feature_with_language(&source)?;
    let scenarios = expand_feature(&feature)?;
    let filter = TagFilter::parse(tags)?;
    let scenarios = select_scenarios(scenarios, &filter);
    Ok(Loaded {
        source,
        feature,
        language,
        scenarios,
    })
}

fn base_url(options: &GherkinOptions) -> Result<Option<Url>, CommandError> {
    match options.base_url.as_deref() {
        Some(base) => {
            let url = Url::parse(base).map_err(|error| {
                CommandError::invalid_argument(format!("--base-url is invalid: {error}"))
            })?;
            if !matches!(url.scheme(), "http" | "https") {
                return Err(CommandError::invalid_argument(
                    "--base-url must use http or https",
                ));
            }
            Ok(Some(url))
        }
        None => Ok(None),
    }
}

/// Spec 044-B: SIGINT/SIGTERM during a run cancel the running space through the daemon
/// (`cancel`), so a long wait ends now; the runner then stops, writes its reports and
/// exits 5.
struct CancelWatcher {
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl CancelWatcher {
    fn start(runner: &Runner) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        nautaz_runtime::signals::install_termination_handlers();
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let current = runner.current_space.clone();
        let socket = runner.socket.clone();
        let handle = std::thread::Builder::new()
            .name("nautaz-gherkin-cancel".into())
            .spawn(move || {
                let mut cancelled: Option<String> = None;
                while !flag.load(Ordering::Relaxed) {
                    if nautaz_runtime::signals::termination_requested() {
                        let space = current.lock().ok().and_then(|c| c.clone());
                        if let Some(space) = space
                            && cancelled.as_deref() != Some(space.as_str())
                        {
                            let _ = daemon_call(
                                &socket,
                                "cancel",
                                &json!({"space": space, "reason": "gherkin runner stopped by a signal"}),
                                "gherkin-cancel",
                            );
                            cancelled = Some(space);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            })
            .ok();
        Self { done, handle }
    }

    fn stop(mut self) {
        self.done.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// A run: the report plus what Cucumber Messages need.
pub struct Execution {
    pub report: RunReport,
    loaded_source: String,
    loaded_feature: Feature,
    language: String,
    scenarios: Vec<ExpandedScenario>,
    started: std::time::SystemTime,
    finished: std::time::SystemTime,
    secrets: SecretStore,
    registry: &'static Registry,
}

fn unix_ms(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn execute(options: &GherkinOptions) -> Result<RunReport, CommandError> {
    execute_run(options).map(|execution| execution.report)
}

/// Spec 044-C: a feature run for a project cell, with its start and stop (unix ms).
pub(crate) fn execute_feature(
    options: &GherkinOptions,
) -> Result<(RunReport, u64, u64), CommandError> {
    execute_run(options).map(|execution| {
        (
            execution.report,
            unix_ms(execution.started),
            unix_ms(execution.finished),
        )
    })
}

fn execute_run(options: &GherkinOptions) -> Result<Execution, CommandError> {
    let registry = registry_for(options.steps.as_deref())?;
    let loaded = load(options)?;
    let secrets = SecretStore::from_cli(&options.secrets)?;
    let mut runner = Runner {
        registry,
        socket: options.socket.clone(),
        base_url: base_url(options)?,
        secrets,
        allow_console_errors: options.allow_console_errors.clone(),
        step_timeout_ms: options.step_timeout_ms,
        current_space: std::sync::Arc::new(Mutex::new(None)),
        evidence: options.evidence.then(|| options.report_locale.clone()),
        viewport: options.viewport,
        allow_credentials: options.allow_credentials,
        ci: options.ci,
        engine: options.engine,
        space_engine: Mutex::new(None),
        unreachable: None,
    };
    let watcher = CancelWatcher::start(&runner);
    let started_at = std::time::SystemTime::now();
    let started = Instant::now();
    let mut results: Vec<ScenarioResult> = Vec::new();
    let mut shared: Option<SharedSpace> = None;
    let mut stopped: Option<String> = None;
    // Spec 057 (N05): without an engine nothing runs. The first scenario carries the error
    // and the rest are «not run», like any infrastructure failure, so every report says it.
    if runner.needs_daemon(&loaded.scenarios) {
        match runner.check_engine() {
            Ok(()) => {}
            Err(error) if error.code == ENGINE_NOT_INSTALLED => {
                results.push(infrastructure_result(
                    &loaded.scenarios[0],
                    &error,
                    &runner.secrets,
                ));
                stopped = Some(error.code);
            }
            Err(error) => runner.unreachable = Some(error),
        }
    }
    for scenario in loaded.scenarios.iter().skip(results.len()) {
        if let Some(code) = &stopped {
            results.push(not_run_result(scenario, code, &runner.secrets));
            continue;
        }
        if shared.as_ref().map(|group| group.group) != scenario.shared_group {
            finish_shared(&runner, shared.take(), &mut results);
            shared = scenario.shared_group.map(|group| SharedSpace {
                group,
                space: None,
                ready: None,
            });
        }
        if nautaz_runtime::signals::termination_requested() {
            stopped = Some("CANCELLED".into());
            results.push(not_run_result(scenario, "CANCELLED", &runner.secrets));
            continue;
        }
        let mut attempts: Vec<Attempt> = Vec::new();
        let result = loop {
            let mut result = match runner.run_scenario(scenario, shared.as_mut()) {
                Ok(result) => result,
                Err(error) => infrastructure_result(scenario, &error, &runner.secrets),
            };
            // Spec 044-B: `--retries` re-runs assertion and timeout failures (never a
            // @shared-space scenario: its space carries the previous attempt's state).
            match scenario_failure(&result) {
                Some((failure, message))
                    if failure.retryable()
                        && scenario.shared_group.is_none()
                        && (attempts.len() as u32) < options.retries
                        && !nautaz_runtime::signals::termination_requested() =>
                {
                    attempts.push(Attempt {
                        failure,
                        message,
                        duration_ms: result.duration_ms,
                        evidence: result.evidence.take(),
                    });
                }
                _ => {
                    result.attempts = attempts;
                    break result;
                }
            }
        };
        stopped = stop_code(&result);
        results.push(result);
    }
    finish_shared(&runner, shared.take(), &mut results);
    watcher.stop();
    let mut report = RunReport {
        feature: loaded.feature.name.clone(),
        path: options.feature.display().to_string(),
        scenarios: results,
        duration_ms: started.elapsed().as_millis() as u64,
    };
    redact_report(&mut report, &runner.secrets);
    Ok(Execution {
        report,
        loaded_source: loaded.source,
        loaded_feature: loaded.feature,
        language: loaded.language,
        scenarios: loaded.scenarios,
        started: started_at,
        finished: std::time::SystemTime::now(),
        secrets: runner.secrets,
        registry,
    })
}

/// Spec 025 `--dry-run`: resolve every selected step without the daemon. Secrets are
/// checked by name only; output text is redacted with the `--secret` values given.
pub fn dry_run(options: &GherkinOptions) -> Result<(Value, bool), CommandError> {
    let source = read_feature(&options.feature)?;
    dry_run_source(
        source,
        &options.feature.display().to_string(),
        options.steps.as_deref(),
        &options.tags,
        &options.secrets,
    )
}

/// [`dry_run`] on feature text (spec 044-B: validates a promoted case before writing it).
pub fn dry_run_source(
    source: String,
    path: &str,
    steps: Option<&Path>,
    tags: &[String],
    secret_specs: &[String],
) -> Result<(Value, bool), CommandError> {
    let registry = registry_for(steps)?;
    let loaded = load_source(source, tags)?;
    let secrets = SecretStore::from_cli(secret_specs)?;
    let mut ok = true;
    let scenarios: Vec<Value> = loaded
        .scenarios
        .iter()
        .map(|scenario| {
            let steps: Vec<Value> = scenario
                .background
                .iter()
                .chain(scenario.steps.iter())
                .map(|step| {
                    let item = prepare_with(step, Ok(registry));
                    let mut entry = json!({
                        "line": step.position.line,
                        "keyword": step.keyword.trim(),
                        "text": step.value,
                    });
                    match &item.resolved {
                        Ok(resolved) => {
                            entry["id"] = json!(resolved.def.id);
                            entry["lang"] = json!(resolved.def.lang.as_str());
                            entry["args"] = Value::Array(
                                resolved.args.iter().map(|arg| arg.to_json()).collect(),
                            );
                            if let Some(argument) = StepArgument::from_step(step) {
                                entry["argument"] = json!(argument.kind().as_str());
                            }
                            // Spec 031 R1: an alias shows its expanded steps.
                            if let StepAction::Alias { steps, .. } = &resolved.action {
                                entry["alias"] = json!({
                                    "source": resolved.def.alias.map(|index| registry.aliases[index].source.clone()),
                                    "steps": steps.iter().map(|step| step.text.as_str()).collect::<Vec<_>>(),
                                });
                            }
                            // Spec 031 R4: secret names of a plan, never their values.
                            if let StepAction::RunPlan { params } = &resolved.action {
                                let names: Vec<String> = plan_secret_refs(params)
                                    .into_iter()
                                    .map(|(_, secret)| secret)
                                    .collect();
                                if !names.is_empty() {
                                    entry["secrets"] = json!(names);
                                }
                            }
                        }
                        Err(error) => {
                            ok = false;
                            entry["error"] = json!({"code": error.code, "message": error.message});
                            if let Some(details) = &error.details {
                                entry["error"]["details"] = details.clone();
                            }
                        }
                    }
                    secrets.redact_value(&entry)
                })
                .collect();
            json!({
                "name": secrets.redact(&scenario.name),
                "line": scenario.line,
                "tags": scenario.tags,
                "steps": steps,
            })
        })
        .collect();
    Ok((
        json!({
            "feature": secrets.redact(&loaded.feature.name),
            "path": path,
            "status": if ok { "resolved" } else { "unresolved" },
            "scenarios": scenarios,
        }),
        ok,
    ))
}

fn message_input<'a>(execution: &'a Execution, uri: &'a str) -> MessageInput<'a> {
    MessageInput {
        registry: execution.registry,
        uri,
        source: &execution.loaded_source,
        feature: &execution.loaded_feature,
        language: &execution.language,
        pickles: execution
            .scenarios
            .iter()
            .zip(&execution.report.scenarios)
            .map(|(scenario, result)| PickleRun { scenario, result })
            .collect(),
        started: execution.started,
        finished: execution.finished,
        success: execution.report.passed(),
    }
}

fn write_report(path: &Path, content: &str) -> Result<(), i32> {
    std::fs::write(path, content).map_err(|error| {
        eprintln!("GHERKIN_REPORT: {}: {error}", path.display());
        2
    })
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

/// Spec 042-B: one session per run, shown as «nautaz-gherkin» in the window.
pub(crate) fn tag_session() {
    crate::client::set_client_tag(Some(nautaz_protocol::ClientTag {
        id: crate::client::session_id("gherkin"),
        kind: "gherkin".into(),
        name: Some("nautaz-gherkin".into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
    }));
}

pub fn run(options: &GherkinOptions) -> i32 {
    tag_session();
    match &options.mode {
        GherkinMode::ListSteps => match registry_for(options.steps.as_deref()) {
            Ok(registry) => {
                print_json(&registry.list());
                0
            }
            Err(error) => {
                eprintln!("{}: {}", error.code, error.message);
                2
            }
        },
        GherkinMode::Suggest(text) => match registry_for(options.steps.as_deref()) {
            Ok(registry) => {
                let suggestions = suggest::suggest(text, &registry.defs, suggest::MAX_SUGGESTIONS);
                print_json(&json!({
                    "text": text,
                    "matches": registry.matching(text).len(),
                    "suggestions": suggestions.iter().map(suggest::Suggestion::to_json).collect::<Vec<_>>(),
                }));
                0
            }
            Err(error) => {
                eprintln!("{}: {}", error.code, error.message);
                2
            }
        },
        // Spec 044-C: `--project FILE` runs the profile's matrix.
        GherkinMode::Run | GherkinMode::DryRun if options.project.is_some() => {
            crate::gherkin_project::run(options)
        }
        GherkinMode::DryRun => match dry_run(options) {
            Ok((value, ok)) => {
                print_json(&value);
                if ok { 0 } else { 1 }
            }
            Err(error) => {
                eprintln!("{}: {}", error.code, error.message);
                2
            }
        },
        GherkinMode::Promote(args) => crate::gherkin_promote::run(args, options.steps.as_deref()),
        GherkinMode::Run => run_feature(options),
    }
}

fn run_feature(options: &GherkinOptions) -> i32 {
    match execute_run(options) {
        Ok(execution) => {
            let report = &execution.report;
            print!("{}", human_summary(report));
            if let Some(error) = engine_error(report) {
                eprintln!("{error}");
            }
            if let Some(path) = &options.json_report {
                let content = serde_json::to_string_pretty(&json_report(
                    &report.feature,
                    &report.path,
                    &report.scenarios,
                ))
                .unwrap_or_else(|_| "{}".into());
                if let Err(code) = write_report(path, &content) {
                    return code;
                }
            }
            if let Some(path) = &options.junit_report
                && let Err(code) =
                    write_report(path, &junit_report(&report.feature, &report.scenarios))
            {
                return code;
            }
            if let Some(path) = &options.messages {
                let uri = options.feature.display().to_string();
                let envelopes = messages::envelopes(&message_input(&execution, &uri));
                let ndjson =
                    messages::to_ndjson(&envelopes, |value| execution.secrets.redact_value(value));
                if let Err(code) = write_report(path, &ndjson) {
                    return code;
                }
            }
            if let Some(path) = &options.ctrf_report {
                let doc = crate::gherkin_ci::ctrf_run_report(
                    report,
                    unix_ms(execution.started),
                    unix_ms(execution.finished),
                );
                let content = serde_json::to_string_pretty(&execution.secrets.redact_value(&doc))
                    .unwrap_or_else(|_| "{}".into());
                if let Err(code) = write_report(path, &content) {
                    return code;
                }
            }
            // Spec 044-B: 0 pass (flaky included), 1 assertion, 3 infrastructure,
            // 4 timeout, 5 cancelled; 2 stays usage/load errors.
            crate::gherkin_ci::exit_code(report)
        }
        Err(error) => {
            eprintln!("{}: {}", error.code, error.message);
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::path::PathBuf;

    const FEATURE: &str = r#"# language: es
@smoke
Característica: Login
  Antecedentes:
    Dado un espacio limpio de 800 por 600

  Esquema del escenario: Login con datos
    Dado la aplicación de fixture en "/login"
    Cuando completo el campo "Email" con "<email>"
    Y pulso el botón "Entrar"
    Entonces aparece "Bienvenido"
    Ejemplos:
      | email |
      | a@example.test |
      | b@example.test |
"#;

    /// F32 helper kept for the original registry test: several candidate actions for one
    /// text are `AMBIGUOUS_STEP` (the registry reports the same code with ids).
    fn unique_action(candidates: Vec<StepAction>) -> Result<StepAction, CommandError> {
        match candidates.len() {
            0 => Err(CommandError::new(
                "UNKNOWN_STEP",
                "step does not match the runner registry",
            )),
            1 => Ok(candidates.into_iter().next().unwrap()),
            count => Err(CommandError::new(
                "AMBIGUOUS_STEP",
                format!("step matches {count} registered patterns"),
            )),
        }
    }

    #[test]
    fn f32_step_registry_parses_spanish_and_english() {
        assert_eq!(
            parse_step("un espacio limpio de 800 por 600").unwrap(),
            StepAction::CleanSpace {
                width: 800,
                height: 600
            }
        );
        assert_eq!(
            parse_step("a clean space of 1024 by 768").unwrap(),
            StepAction::CleanSpace {
                width: 1024,
                height: 768
            }
        );
        assert_eq!(
            parse_step("la aplicación de fixture en \"/login\"").unwrap(),
            StepAction::Fixture {
                path: "/login".into()
            }
        );
        assert_eq!(
            parse_step("the fixture app at \"/login\"").unwrap(),
            StepAction::Fixture {
                path: "/login".into()
            }
        );
        assert_eq!(
            parse_step("completo el campo \"Email\" con el secreto \"PASSWORD\"").unwrap(),
            StepAction::FillSecret {
                field: "Email".into(),
                secret: "PASSWORD".into()
            }
        );
        assert_eq!(
            parse_step("I fill \"Email\" with \"a@b.test\"").unwrap(),
            StepAction::Fill {
                field: "Email".into(),
                value: "a@b.test".into()
            }
        );
        assert_eq!(
            parse_step("pulso el botón \"Entrar\"").unwrap(),
            StepAction::ClickButton {
                name: "Entrar".into()
            }
        );
        assert_eq!(
            parse_step("I click \"Aceptar\"").unwrap(),
            StepAction::Click {
                name: "Aceptar".into()
            }
        );
        assert_eq!(
            parse_step("espero 500 ms").unwrap(),
            StepAction::WaitMs { ms: 500 }
        );
        assert_eq!(
            parse_step("capturo evidencia").unwrap(),
            StepAction::Capture
        );
        assert_eq!(
            parse_step("no hay errores JavaScript no permitidos").unwrap(),
            StepAction::NoConsoleErrors
        );
        assert_eq!(
            parse_step("paso que no existe").unwrap_err().code,
            "UNKNOWN_STEP"
        );
        assert_eq!(
            unique_action(vec![
                StepAction::Press {
                    key: "Enter".into()
                },
                StepAction::Press {
                    key: "Escape".into()
                }
            ])
            .unwrap_err()
            .code,
            "AMBIGUOUS_STEP"
        );
    }

    #[test]
    fn f32_secrets_resolve_and_redact() {
        let store =
            SecretStore::from_cli(&["PASSWORD=s3cr3t-value".into(), "TOKEN=a=b=c".into()]).unwrap();
        assert_eq!(store.resolve("PASSWORD").unwrap(), "s3cr3t-value");
        assert_eq!(store.resolve("password").unwrap(), "s3cr3t-value");
        assert_eq!(store.resolve("TOKEN").unwrap(), "a=b=c");
        assert_eq!(
            store.resolve("MISSING").unwrap_err().code,
            "SECRET_NOT_FOUND"
        );
        assert_eq!(
            store.redact("value=s3cr3t-value token=a=b=c"),
            "value=[redacted] token=[redacted]"
        );
    }

    #[test]
    fn f32_official_parser_expands_outline_and_filters_tags() {
        let feature = parse_feature_text(FEATURE).unwrap();
        let scenarios = expand_feature(&feature).unwrap();
        assert_eq!(scenarios.len(), 2);
        assert!(
            scenarios
                .iter()
                .all(|scenario| scenario.name.contains("Login con datos"))
        );
        assert_eq!(
            scenarios[0].steps[1].value,
            "completo el campo \"Email\" con \"a@example.test\""
        );
        assert_eq!(
            scenarios[1].steps[1].value,
            "completo el campo \"Email\" con \"b@example.test\""
        );
        assert_eq!(scenarios[0].background.len(), 1);
        assert!(scenarios[0].tags.contains(&"@smoke".to_string()));

        let filter = TagFilter::parse(&["@smoke".into(), "~@wip".into()]).unwrap();
        assert!(filter.matches(&scenarios[0].tags));
        assert!(!filter.matches(&["@other".to_string()]));
        assert!(!filter.matches(&["@smoke".to_string(), "@wip".to_string()]));
        let or_filter = TagFilter::parse(&["@smoke,@mobile".into()]).unwrap();
        assert!(or_filter.matches(&["@mobile".to_string()]));
    }

    #[test]
    fn f32_reports_include_status_and_escape_xml() {
        let scenarios = vec![ScenarioResult {
            name: "A <scenario>".into(),
            tags: vec!["@smoke".into()],
            steps: vec![
                StepResult {
                    keyword: "Dado".into(),
                    text: "un paso".into(),
                    status: "passed".into(),
                    duration_ms: 2,
                    error: None,
                    line: 0,
                    code: None,
                    details: None,
                    definitions: Vec::new(),
                    captures: Vec::new(),
                },
                StepResult {
                    keyword: "Entonces".into(),
                    text: "falla & algo".into(),
                    status: "failed".into(),
                    duration_ms: 3,
                    error: Some("expected <x> & y".into()),
                    line: 0,
                    code: None,
                    details: None,
                    definitions: Vec::new(),
                    captures: Vec::new(),
                },
            ],
            duration_ms: 5,
            error: None,
            ..Default::default()
        }];
        let json_value = json_report("Demo", "/tmp/demo.feature", &scenarios);
        assert_eq!(json_value["feature"], "Demo");
        assert_eq!(json_value["scenarios"][0]["steps"][1]["status"], "failed");
        assert_eq!(json_value["scenarios"][0]["tags"][0], "@smoke");

        let xml = junit_report("Demo & Friends", &scenarios);
        assert!(xml.starts_with("<?xml"));
        assert!(xml.contains("A &lt;scenario&gt;"));
        assert!(xml.contains("expected &lt;x&gt; &amp; y"));
        assert!(xml.contains("<failure"));
        assert!(xml.contains("tests=\"1\""));
        assert!(xml.contains("failures=\"1\""));
    }

    const S025_FEATURE: &str = r#"@demo
Feature: Messages <demo>

  Background:
    Given a clean space of 800 by 600

  @outline
  Scenario Outline: Form for <who>
    Given the fixture app at "/form"
    When I fill the form:
      | field | value   |
      | Email | <email> |
    And I type:
      """
      hola <who>
      s3cr3t-value
      """
    Then I see "Hi <who>"
    And I type "s3cr3t-value"

    Examples:
      | who | email          |
      | Ana | ana@example.test |

  Scenario: Unknown and plan
    Given I run the plan:
      ```json
      {"steps":[{"op":"press","key":"Tab"}]}
      ```
    When I clik the button "Entrar"
    Then I see "x"
"#;

    fn simulate(scenario: &ExpandedScenario) -> ScenarioResult {
        let mut steps = Vec::new();
        let mut failed = false;
        for step in scenario.background.iter().chain(scenario.steps.iter()) {
            let item = prepare(step);
            let mut result = StepResult::new(step, if failed { "skipped" } else { "passed" });
            result.definitions = item.definitions.clone();
            result.duration_ms = 3;
            match &item.resolved {
                Ok(resolved) => result.captures = resolved.captures.clone(),
                Err(error) if !failed => {
                    result.status = "failed".into();
                    result.code = Some(error.code.clone());
                    result.error = Some(format!(
                        "line {}: {}: {}",
                        result.line, error.code, error.message
                    ));
                    result.details = error.details.clone();
                    failed = true;
                }
                Err(_) => {}
            }
            steps.push(result);
        }
        ScenarioResult {
            name: scenario.name.clone(),
            tags: scenario.tags.clone(),
            steps,
            duration_ms: 10,
            error: None,
            ..Default::default()
        }
    }

    #[test]
    fn s025_r5_outline_substitutes_in_tables_and_docstrings() {
        let scenarios = expand_feature(&parse_feature_text(S025_FEATURE).unwrap()).unwrap();
        let outline = &scenarios[0];
        assert_eq!(outline.name, "Form for <who> [Ana | ana@example.test]");
        let form = &outline.steps[1];
        assert_eq!(
            form.table.as_ref().unwrap().rows[1],
            vec!["Email", "ana@example.test"]
        );
        let typed = &outline.steps[2];
        assert!(typed.docstring.as_ref().unwrap().contains("hola Ana"));
        assert_eq!(outline.steps[3].value, "I see \"Hi Ana\"");
        let resolved = prepare(form).resolved.unwrap();
        assert!(matches!(
            resolved.action,
            StepAction::FormFill { ref rows } if rows[0].value == FormValue::Text("ana@example.test".into())
        ));
        assert_eq!(
            outline.example_row_line,
            Some(23),
            "line of the Examples body row"
        );
    }

    /// Minimal JSON Schema (draft 2020-12 subset used by cucumber/messages) validator.
    fn schema_check(
        dir: &Path,
        file: &str,
        schema: &Value,
        value: &Value,
        path: &str,
    ) -> Result<(), String> {
        if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
            if let Some(name) = reference.strip_prefix("#/definitions/") {
                let root: Value =
                    serde_json::from_str(&std::fs::read_to_string(dir.join(file)).unwrap())
                        .unwrap();
                return schema_check(dir, file, &root["definitions"][name], value, path);
            }
            let target = reference.trim_start_matches("./");
            let root: Value = serde_json::from_str(
                &std::fs::read_to_string(dir.join(target)).map_err(|e| format!("{target}: {e}"))?,
            )
            .unwrap();
            return schema_check(dir, target, &root, value, path);
        }
        if let Some(kind) = schema.get("type").and_then(Value::as_str) {
            let ok = match kind {
                "string" => value.is_string(),
                "integer" => value.is_i64() || value.is_u64(),
                "number" => value.is_number(),
                "boolean" => value.is_boolean(),
                "array" => value.is_array(),
                "object" => value.is_object(),
                other => return Err(format!("{path}: unsupported type {other}")),
            };
            if !ok {
                return Err(format!("{path}: expected {kind}, got {value}"));
            }
        }
        if let Some(options) = schema.get("enum").and_then(Value::as_array)
            && !options.contains(value)
        {
            return Err(format!("{path}: {value} not in {options:?}"));
        }
        if let Some(minimum) = schema.get("minimum").and_then(Value::as_f64)
            && value.as_f64().is_some_and(|number| number < minimum)
        {
            return Err(format!("{path}: below minimum"));
        }
        if let Some(maximum) = schema.get("maximum").and_then(Value::as_f64)
            && value.as_f64().is_some_and(|number| number > maximum)
        {
            return Err(format!("{path}: above maximum"));
        }
        if let Some(items) = value.as_array() {
            if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
                && (items.len() as u64) < min
            {
                return Err(format!("{path}: fewer than {min} items"));
            }
            if let Some(item_schema) = schema.get("items") {
                for (index, item) in items.iter().enumerate() {
                    schema_check(dir, file, item_schema, item, &format!("{path}[{index}]"))?;
                }
            }
        }
        if let Some(object) = value.as_object() {
            let properties = schema.get("properties").and_then(Value::as_object);
            for required in schema
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let key = required.as_str().unwrap();
                if !object.contains_key(key) {
                    return Err(format!("{path}: missing required {key}"));
                }
            }
            for (key, item) in object {
                match properties.and_then(|properties| properties.get(key)) {
                    Some(property) => {
                        schema_check(dir, file, property, item, &format!("{path}.{key}"))?
                    }
                    None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                        return Err(format!("{path}: unknown property {key}"));
                    }
                    None => {}
                }
            }
        }
        Ok(())
    }

    fn s025_execution(secret: &str) -> (Vec<Value>, SecretStore) {
        let (feature, language) = parse_feature_with_language(S025_FEATURE).unwrap();
        let scenarios = expand_feature(&feature).unwrap();
        let results: Vec<ScenarioResult> = scenarios.iter().map(simulate).collect();
        let secrets = SecretStore::from_cli(&[format!("TOKEN={secret}")]).unwrap();
        let input = MessageInput {
            registry: registry().unwrap(),
            uri: "features/demo.feature",
            source: S025_FEATURE,
            feature: &feature,
            language: &language,
            pickles: scenarios
                .iter()
                .zip(&results)
                .map(|(scenario, result)| PickleRun { scenario, result })
                .collect(),
            started: std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            finished: std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_001),
            success: false,
        };
        (messages::envelopes(&input), secrets)
    }

    #[test]
    fn s025_r11_messages_envelopes_validate_against_schemas() {
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cucumber-messages-35.0.0");
        let envelope_schema: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("Envelope.schema.json")).unwrap(),
        )
        .unwrap();
        let (envelopes, _) = s025_execution("unused-secret");
        for (index, envelope) in envelopes.iter().enumerate() {
            assert_eq!(
                envelope.as_object().unwrap().len(),
                1,
                "one message per envelope"
            );
            schema_check(
                &dir,
                "Envelope.schema.json",
                &envelope_schema,
                envelope,
                &format!("#{index}"),
            )
            .unwrap_or_else(|error| panic!("{error}\n{envelope:#}"));
        }
        for broken in [
            json!({"testRunFinished": {"timestamp": {"seconds": 1, "nanos": 0}}}),
            json!({"testStepFinished": {"testCaseStartedId": "1", "testStepId": "2",
                "timestamp": {"seconds": 1, "nanos": 0},
                "testStepResult": {"duration": {"seconds": 0, "nanos": 0}, "status": "BOGUS"}}}),
            json!({"pickle": {"id": "1"}, "extra": 1}),
        ] {
            assert!(
                schema_check(&dir, "Envelope.schema.json", &envelope_schema, &broken, "#").is_err(),
                "the validator rejects {broken}"
            );
        }
        let kinds: Vec<&str> = envelopes
            .iter()
            .map(|envelope| {
                envelope
                    .as_object()
                    .unwrap()
                    .keys()
                    .next()
                    .unwrap()
                    .as_str()
            })
            .collect();
        assert_eq!(&kinds[..3], ["meta", "source", "gherkinDocument"]);
        assert_eq!(kinds.iter().filter(|kind| **kind == "pickle").count(), 2);
        assert_eq!(kinds.iter().filter(|kind| **kind == "testCase").count(), 2);
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| **kind == "stepDefinition")
                .count(),
            crate::gherkin::steps::definitions().len()
        );
        assert_eq!(kinds.last(), Some(&"testRunFinished"));
        let statuses: Vec<&str> = envelopes
            .iter()
            .filter_map(|envelope| envelope.get("testStepFinished"))
            .map(|finished| finished["testStepResult"]["status"].as_str().unwrap())
            .collect();
        assert!(
            statuses.contains(&"PASSED")
                && statuses.contains(&"UNDEFINED")
                && statuses.contains(&"SKIPPED")
        );
        assert!(
            kinds.contains(&"suggestion"),
            "undefined steps carry suggestions"
        );
        assert_eq!(envelopes[0]["meta"]["protocolVersion"], "35.0.0");
        let rerun = s025_execution("unused-secret").0;
        assert_eq!(envelopes, rerun, "deterministic ids and order");
    }

    #[test]
    fn s025_r12_dry_run_and_messages_redact_secrets() {
        let (envelopes, secrets) = s025_execution("s3cr3t-value");
        let ndjson = messages::to_ndjson(&envelopes, |value| secrets.redact_value(value));
        assert!(!ndjson.contains("s3cr3t-value"));
        assert!(ndjson.contains("[redacted]"));
        assert_eq!(ndjson.lines().count(), envelopes.len());

        let path = std::env::temp_dir().join(format!("nautaz-s025-{}.feature", std::process::id()));
        std::fs::write(&path, S025_FEATURE).unwrap();
        let options = GherkinOptions {
            mode: GherkinMode::DryRun,
            socket: std::path::PathBuf::new(),
            feature: path.clone(),
            base_url: None,
            secrets: vec!["TOKEN=s3cr3t-value".into()],
            allow_console_errors: Vec::new(),
            tags: Vec::new(),
            json_report: None,
            junit_report: None,
            messages: None,
            connect_timeout: None,
            steps: None,
            step_timeout_ms: crate::gherkin::params::DEFAULT_STEP_TIMEOUT_MS,
            ctrf_report: None,
            retries: 0,
            evidence: false,
            report_locale: None,
            project: None,
            viewport: None,
            artifacts_dir: None,
            allow_credentials: false,
            ci: false,
            engine: None,
        };
        let (value, ok) = dry_run(&options).unwrap();
        std::fs::remove_file(&path).ok();
        let text = value.to_string();
        assert!(!ok, "the unknown step makes the dry run fail");
        assert!(!text.contains("s3cr3t-value"));
        assert!(text.contains("[redacted]"));
        let steps = &value["scenarios"][0]["steps"];
        assert_eq!(steps[0]["id"], "space.clean");
        assert_eq!(steps[2]["id"], "form.fill");
        assert_eq!(steps[2]["argument"], "dataTable");
        let unknown = &value["scenarios"][1]["steps"][2];
        assert_eq!(unknown["error"]["code"], "UNKNOWN_STEP");
        assert_eq!(
            unknown["error"]["details"]["suggestions"][0]["id"],
            "click.role"
        );
    }

    #[test]
    fn s025_load_error_fails_the_scenario_before_any_daemon_call() {
        let runner = Runner {
            registry: registry().unwrap(),
            socket: std::path::PathBuf::from("/nonexistent/nautaz-s025.sock"),
            base_url: None,
            secrets: SecretStore::from_cli(&[]).unwrap(),
            allow_console_errors: Vec::new(),
            step_timeout_ms: STEP_TIMEOUT_MS,
            current_space: Default::default(),
            evidence: None,
            viewport: None,
            allow_credentials: false,
            ci: false,
            engine: None,
            space_engine: Mutex::new(None),
            unreachable: None,
        };
        let scenarios = expand_feature(&parse_feature_text(S025_FEATURE).unwrap()).unwrap();
        let result = runner.run_scenario(&scenarios[1], None).unwrap();
        assert!(!result.passed());
        let statuses: Vec<&str> = result
            .steps
            .iter()
            .map(|step| step.status.as_str())
            .collect();
        assert_eq!(statuses, ["skipped", "skipped", "failed", "skipped"]);
        assert_eq!(result.steps[2].code.as_deref(), Some("UNKNOWN_STEP"));
        let report = json_report("F", "f", &[result]);
        assert_eq!(
            report["summary"]["steps"], 1,
            "skipped steps stay out of the JSON report"
        );
    }

    /// A daemon double on a Unix socket: answers `capabilities` with `caps`, refuses the
    /// rest, and reports every method it was asked for.
    #[cfg(unix)]
    fn fake_daemon(name: &str, caps: Value) -> (PathBuf, std::sync::Arc<Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        let path = std::env::temp_dir().join(format!("nautaz-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                // Parsed like the real daemon does, so a malformed request fails here.
                serde_json::from_str::<nautaz_protocol::Request>(&line).unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                let method = request["method"].as_str().unwrap().to_string();
                log.lock().unwrap().push(method.clone());
                let reply = if method == "capabilities" {
                    json!({"id": request["id"], "ok": true, "result": caps})
                } else {
                    json!({"id": request["id"], "ok": false,
                        "error": {"code": "RENDERER_CRASHED", "message": "fake"}})
                };
                writeln!(stream, "{reply}").unwrap();
            }
        });
        (path, seen)
    }

    #[cfg(unix)]
    fn run_options(name: &str, socket: PathBuf) -> GherkinOptions {
        let feature =
            std::env::temp_dir().join(format!("nautaz-{name}-{}.feature", std::process::id()));
        std::fs::write(
            &feature,
            "Feature: F\n  Scenario: broken step\n    Given nothing like this exists\n  Scenario: one\n    Given a clean space of 800 by 600\n  Scenario: two\n    Given a clean space of 800 by 600\n",
        )
        .unwrap();
        GherkinOptions {
            mode: GherkinMode::Run,
            socket,
            feature,
            base_url: None,
            secrets: Vec::new(),
            allow_console_errors: Vec::new(),
            tags: Vec::new(),
            json_report: None,
            junit_report: None,
            messages: None,
            connect_timeout: None,
            steps: None,
            step_timeout_ms: STEP_TIMEOUT_MS,
            ctrf_report: None,
            retries: 2,
            evidence: false,
            report_locale: None,
            project: None,
            viewport: None,
            artifacts_dir: None,
            allow_credentials: false,
            ci: false,
            engine: None,
        }
    }

    #[cfg(unix)]
    #[test]
    fn n05_without_an_engine_no_scenario_runs_and_the_exit_is_infrastructure() {
        let (socket, seen) = fake_daemon(
            "n05a",
            json!({"engine": "none", "browserAvailable": false, "engines": []}),
        );
        let options = run_options("n05a", socket);
        let report = execute(&options).unwrap();
        assert_eq!(*seen.lock().unwrap(), ["capabilities"]);
        assert_eq!(crate::gherkin_ci::exit_code(&report), 3);
        assert_eq!(report.scenarios.len(), 3);
        assert_eq!(
            report.scenarios[0].error_code.as_deref(),
            Some("ENGINE_NOT_INSTALLED")
        );
        assert!(report.scenarios[0].steps.is_empty());
        assert!(
            engine_error(&report)
                .unwrap()
                .starts_with("ENGINE_NOT_INSTALLED: ")
        );
        for scenario in &report.scenarios[1..] {
            assert_eq!(scenario.not_run.as_deref(), Some("ENGINE_NOT_INSTALLED"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn n05_with_an_engine_the_run_starts_as_before() {
        let (socket, seen) = fake_daemon("n05b", json!({"engine": "cef"}));
        let report = execute(&run_options("n05b", socket)).unwrap();
        // The unresolved step still fails on its own; the next scenario reaches the daemon.
        assert_eq!(report.scenarios[0].error_code, None);
        assert_eq!(
            report.scenarios[1].error_code.as_deref(),
            Some("RENDERER_CRASHED")
        );
        assert_eq!(*seen.lock().unwrap(), ["capabilities", "space.create"]);
    }

    #[test]
    fn s031_r3_long_step_timeouts_are_split_into_protocol_slices() {
        assert_eq!(timeout_slices(5_000), [5_000]);
        assert_eq!(timeout_slices(0), [0]);
        assert_eq!(timeout_slices(30_000), [30_000]);
        assert_eq!(timeout_slices(45_000), [30_000, 15_000]);
        assert_eq!(timeout_slices(60_000), [30_000, 30_000]);
    }

    #[test]
    fn s031_r4_plan_secrets_from_env_are_redacted_in_every_report() {
        let value = "env-s3cr3t-031";
        // SAFETY: a variable name used only by this test.
        unsafe { std::env::set_var("NAUTAZ_SECRET_S031_PLAN_ENV", value) };
        let secrets = SecretStore::from_cli(&["PASSWORD=cli-s3cr3t-031".into()]).unwrap();
        let params = crate::gherkin::args::plan_params(
            r#"{"steps":[{"op":"type","text":"${secret_s031_plan_env}/${secret_PASSWORD}"}]}"#,
            Some("json"),
        )
        .unwrap();
        let sent = plan_with_secrets(&params, &secrets).unwrap();
        assert_eq!(sent["variables"]["secret_s031_plan_env"], value);
        assert_eq!(sent["variables"]["secret_PASSWORD"], "cli-s3cr3t-031");
        let leak = format!("typed {value} and cli-s3cr3t-031");
        let scenario = ScenarioResult {
            name: leak.clone(),
            tags: vec![],
            steps: vec![StepResult {
                keyword: "When".into(),
                text: "I run the plan:".into(),
                status: "failed".into(),
                duration_ms: 1,
                error: Some(leak.clone()),
                line: 3,
                code: Some("PLAN_FAILED".into()),
                details: Some(json!({"planError": {"message": leak.clone()}})),
                definitions: vec!["plan.run/en".into()],
                captures: vec![],
            }],
            duration_ms: 1,
            error: None,
            ..Default::default()
        };
        let mut report = RunReport {
            feature: leak.clone(),
            path: "f.feature".into(),
            scenarios: vec![scenario],
            duration_ms: 1,
        };
        redact_report(&mut report, &secrets);
        let outputs = [
            human_summary(&report),
            json_report(&report.feature, &report.path, &report.scenarios).to_string(),
            junit_report(&report.feature, &report.scenarios),
        ];
        for output in outputs {
            assert!(!output.contains(value), "{output}");
            assert!(!output.contains("cli-s3cr3t-031"), "{output}");
            assert!(output.contains("[redacted]"), "{output}");
        }
        unsafe { std::env::remove_var("NAUTAZ_SECRET_S031_PLAN_ENV") };
    }

    const S031_SHARED: &str = r#"Feature: Shared space
  Background:
    Given a clean space of 800 by 600

  Scenario: Alone
    Then I see "a"

  @shared-space @session
  Rule: Logged in
    Background:
      Given the fixture app at "/login"

    @first
    Scenario: One
      Then I see "one"

    Scenario Outline: Many <n>
      Then I see "<n>"
      Examples:
        | n   |
        | two |
        | three |

  Rule: Separate
    Scenario: Clean
      Then I see "clean"
"#;

    #[test]
    fn s031_r2_shared_space_rule_groups_scenarios_and_runs_background_once() {
        let scenarios = expand_feature(&parse_feature_text(S031_SHARED).unwrap()).unwrap();
        let groups: Vec<Option<usize>> = scenarios.iter().map(|s| s.shared_group).collect();
        assert_eq!(groups, [None, Some(0), Some(0), Some(0), None]);
        let all = select_scenarios(scenarios.clone(), &TagFilter::parse(&[]).unwrap());
        let backgrounds: Vec<usize> = all.iter().map(|s| s.background.len()).collect();
        assert_eq!(
            backgrounds,
            [1, 2, 0, 0, 1],
            "the Rule background runs once"
        );
        assert!(all[1].tags.contains(&SHARED_SPACE_TAG.to_string()));
        // Filtered: the first selected member of the group carries the background.
        let filtered = select_scenarios(scenarios, &TagFilter::parse(&["~@first".into()]).unwrap());
        let names: Vec<&str> = filtered.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            ["Alone", "Many <n> [two]", "Many <n> [three]", "Clean"]
        );
        let backgrounds: Vec<usize> = filtered.iter().map(|s| s.background.len()).collect();
        assert_eq!(backgrounds, [1, 2, 0, 1]);
    }

    #[test]
    fn s031_r2_shared_space_tag_only_on_a_rule() {
        for text in [
            "@shared-space\nFeature: F\n  Scenario: S\n    Then I see \"a\"\n",
            "Feature: F\n  @shared-space\n  Scenario: S\n    Then I see \"a\"\n",
            "Feature: F\n  Rule: R\n    @shared-space\n    Scenario: S\n      Then I see \"a\"\n",
        ] {
            let error = expand_feature(&parse_feature_text(text).unwrap()).unwrap_err();
            assert_eq!(error.code, "INVALID_FEATURE", "{text}");
            assert!(error.message.contains("@shared-space"), "{}", error.message);
        }
    }

    #[test]
    fn s031_r2_failed_shared_background_fails_the_rest_without_running() {
        let runner = Runner {
            registry: registry().unwrap(),
            socket: std::path::PathBuf::from("/nonexistent/nautaz-s031.sock"),
            base_url: None,
            secrets: SecretStore::from_cli(&[]).unwrap(),
            allow_console_errors: Vec::new(),
            step_timeout_ms: STEP_TIMEOUT_MS,
            current_space: Default::default(),
            evidence: None,
            viewport: None,
            allow_credentials: false,
            ci: false,
            engine: None,
            space_engine: Mutex::new(None),
            unreachable: None,
        };
        let text = "Feature: F\n  @shared-space\n  Rule: R\n    Background:\n      Given I clik \"x\"\n\n    Scenario: A\n      Then I see \"a\"\n\n    Scenario: B\n      Then I see \"b\"\n";
        let scenarios = select_scenarios(
            expand_feature(&parse_feature_text(text).unwrap()).unwrap(),
            &TagFilter::parse(&[]).unwrap(),
        );
        let mut group = SharedSpace {
            group: 0,
            space: None,
            ready: None,
        };
        // A load error in the first scenario: nothing runs, no daemon call, group not ready.
        let first = runner
            .run_scenario(&scenarios[0], Some(&mut group))
            .unwrap();
        assert_eq!(first.steps[0].code.as_deref(), Some("UNKNOWN_STEP"));
        assert_eq!(group.ready, Some(false));
        assert!(group.space.is_none());
        let second = runner
            .run_scenario(&scenarios[1], Some(&mut group))
            .unwrap();
        assert!(!second.passed());
        assert_eq!(second.steps.len(), 1, "no Background in later scenarios");
        assert_eq!(
            second.steps[0].code.as_deref(),
            Some("SHARED_BACKGROUND_FAILED")
        );
    }
}
