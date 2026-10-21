//! F32 native Gherkin runner. Pure parsing/registry/report logic lives here;
//! the daemon transport is exercised by E2E.

use crate::CommandError;
use crate::cli::{GherkinOptions, daemon_call};
use gherkin::{Feature, GherkinEnv, Scenario, Step};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use url::Url;

pub const STEP_TIMEOUT_MS: u64 = 5_000;
pub const DEFAULT_VIEWPORT_WIDTH: u32 = 1280;
pub const DEFAULT_VIEWPORT_HEIGHT: u32 = 800;
pub const MAX_WAIT_MS: u64 = 60_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepAction {
    CleanSpace { width: u32, height: u32 },
    Fixture { path: String },
    Navigate { url: String },
    Fill { field: String, value: String },
    FillSecret { field: String, secret: String },
    ClickButton { name: String },
    Click { name: String },
    Type { text: String },
    Press { key: String },
    See { text: String },
    UrlContains { text: String },
    WaitMs { ms: u64 },
    Capture,
    NoConsoleErrors,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedScenario {
    pub name: String,
    pub tags: Vec<String>,
    pub background: Vec<Step>,
    pub steps: Vec<Step>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    pub keyword: String,
    pub text: String,
    pub status: String,
    pub duration_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioResult {
    pub name: String,
    pub tags: Vec<String>,
    pub steps: Vec<StepResult>,
    pub duration_ms: u64,
    pub error: Option<String>,
}

impl ScenarioResult {
    pub fn passed(&self) -> bool {
        self.error.is_none() && self.steps.iter().all(|step| step.error.is_none())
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
        self.scenarios.len() - self.passed_scenarios()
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

fn canonical_secret_name(name: &str) -> String {
    name.trim()
        .to_ascii_uppercase()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '_'
            }
        })
        .collect()
}

pub fn parse_step(text: &str) -> Result<StepAction, CommandError> {
    let text = text.trim();
    let mut candidates = Vec::new();

    if let Some(action) = parse_clean_space(text) {
        candidates.push(action);
    }
    for (prefix, action) in [
        ("la aplicación de fixture en ", "fixture"),
        ("the fixture app at ", "fixture"),
        ("navego a ", "navigate"),
        ("I navigate to ", "navigate"),
    ] {
        if let Some(value) = quoted_after(text, prefix) {
            candidates.push(match action {
                "fixture" => StepAction::Fixture { path: value },
                _ => StepAction::Navigate { url: value },
            });
        }
    }
    for (prefix, secret) in [("completo el campo ", false), ("I fill ", false)] {
        if let Some(action) = parse_fill(text, prefix, secret) {
            candidates.push(action);
        }
    }
    if let Some((field, secret)) = parse_secret_fill(text) {
        candidates.push(StepAction::FillSecret { field, secret });
    }
    for (prefix, action) in [
        ("pulso el botón ", "button"),
        ("I click the button ", "button"),
        ("hago clic en ", "click"),
        ("I click ", "click"),
    ] {
        if let Some(value) = quoted_after(text, prefix) {
            if action == "button" {
                candidates.push(StepAction::ClickButton { name: value });
            } else if action == "click" {
                candidates.push(StepAction::Click { name: value });
            }
        }
    }
    for prefix in ["escribo ", "I type "] {
        if let Some(value) = quoted_after(text, prefix) {
            candidates.push(StepAction::Type { text: value });
        }
    }
    for prefix in ["pulso ", "I press "] {
        if let Some(value) = press_after(text, prefix) {
            candidates.push(StepAction::Press { key: value });
        }
    }
    for (prefix, action) in [
        ("aparece ", "see"),
        ("I see ", "see"),
        ("la URL contiene ", "url"),
        ("the URL contains ", "url"),
    ] {
        if let Some(value) = quoted_after(text, prefix) {
            if action == "see" {
                candidates.push(StepAction::See { text: value });
            } else {
                candidates.push(StepAction::UrlContains { text: value });
            }
        }
    }
    for prefix in ["espero ", "I wait "] {
        if let Some(value) = wait_after(text, prefix) {
            candidates.push(StepAction::WaitMs { ms: value });
        }
    }
    if matches!(text, "capturo evidencia" | "I capture evidence") {
        candidates.push(StepAction::Capture);
    }
    if matches!(
        text,
        "no hay errores JavaScript no permitidos" | "there are no unexpected JavaScript errors"
    ) {
        candidates.push(StepAction::NoConsoleErrors);
    }

    unique_action(candidates)
}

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

fn quoted_after(text: &str, prefix: &str) -> Option<String> {
    let rest = text.strip_prefix(prefix)?;
    let (value, tail) = take_quoted(rest.trim_start())?;
    if !tail.trim().is_empty() {
        return None;
    }
    Some(value)
}

fn take_quoted(input: &str) -> Option<(String, &str)> {
    let input = input.strip_prefix('"')?;
    let mut escaped = false;
    for (index, character) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if character == '"' {
            let value = input[..index].replace("\\\"", "\"");
            return Some((value, &input[index + 1..]));
        }
    }
    None
}

fn parse_fill(text: &str, prefix: &str, _secret: bool) -> Option<StepAction> {
    let rest = text.strip_prefix(prefix)?;
    let (field, tail) = take_quoted(rest.trim_start())?;
    let conjunction = if prefix.starts_with("I ") {
        "with "
    } else {
        "con "
    };
    let tail = tail.trim_start().strip_prefix(conjunction)?;
    let (value, tail) = take_quoted(tail.trim_start())?;
    if !tail.trim().is_empty() {
        return None;
    }
    Some(StepAction::Fill { field, value })
}

fn parse_secret_fill(text: &str) -> Option<(String, String)> {
    for prefix in ["completo el campo ", "I fill "] {
        let Some(rest) = text.strip_prefix(prefix) else {
            continue;
        };
        let Some((field, tail)) = take_quoted(rest.trim_start()) else {
            continue;
        };
        let conjunction = if prefix.starts_with("I ") {
            "with secret "
        } else {
            "con el secreto "
        };
        let Some(tail) = tail.trim_start().strip_prefix(conjunction) else {
            continue;
        };
        let Some((secret, tail)) = take_quoted(tail.trim_start()) else {
            continue;
        };
        if tail.trim().is_empty() {
            return Some((field, secret));
        }
    }
    None
}

fn press_after(text: &str, prefix: &str) -> Option<String> {
    let rest = text.strip_prefix(prefix)?.trim();
    if rest.is_empty() || rest.starts_with("el botón ") || rest.starts_with("the button ") {
        return None;
    }
    if let Some(quoted) = rest
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
    {
        if !quoted.is_empty() {
            return Some(quoted.to_string());
        }
    }
    Some(rest.to_string())
}

fn parse_clean_space(text: &str) -> Option<StepAction> {
    for (prefix, separator) in [
        ("un espacio limpio de ", " por "),
        ("a clean space of ", " by "),
    ] {
        let Some(rest) = text.strip_prefix(prefix) else {
            continue;
        };
        let Some((width, height)) = rest.split_once(separator) else {
            return None;
        };
        let width = width.trim().parse::<u32>().ok()?;
        let height = height.trim().parse::<u32>().ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        return Some(StepAction::CleanSpace { width, height });
    }
    None
}

fn wait_after(text: &str, prefix: &str) -> Option<u64> {
    let rest = text.strip_prefix(prefix)?.trim();
    let rest = rest.strip_suffix("ms")?.trim();
    rest.parse::<u64>()
        .ok()
        .filter(|value| *value <= MAX_WAIT_MS)
}

fn parse_feature_text(text: &str) -> Result<Feature, CommandError> {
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
            Ok(feature) => return Ok(feature),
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

fn parse_feature_file(path: &Path) -> Result<Feature, CommandError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        CommandError::new(
            "GHERKIN_IO",
            format!("could not read feature {}: {error}", path.display()),
        )
    })?;
    parse_feature_text(&text)
}

fn expand_feature(feature: &Feature) -> Result<Vec<ExpandedScenario>, CommandError> {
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
        )?);
    }
    for rule in &feature.rules {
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
            scenarios.extend(expand_scenario(scenario, &rule_tags, &background)?);
        }
    }
    Ok(scenarios)
}

fn expand_scenario(
    scenario: &Scenario,
    inherited_tags: &[String],
    background: &[Step],
) -> Result<Vec<ExpandedScenario>, CommandError> {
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
        }]);
    }
    let mut expanded = Vec::new();
    for examples in &scenario.examples {
        let rows = examples
            .table
            .as_ref()
            .map(|table| table.rows.as_slice())
            .ok_or_else(|| CommandError::new("INVALID_FEATURE", "Examples without a data table"))?;
        if rows.len() < 2 {
            return Err(CommandError::new(
                "INVALID_FEATURE",
                "Examples must have a header and at least one row",
            ));
        }
        let headers = &rows[0];
        for row in &rows[1..] {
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
            });
        }
    }
    Ok(expanded)
}

fn substitute_step(step: &Step, values: &BTreeMap<&str, &str>) -> Step {
    let mut step = step.clone();
    for (name, value) in values {
        step.value = step.value.replace(&format!("<{name}>"), value);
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
        .map(|scenario| scenario.steps.len())
        .sum::<usize>();
    let failed = scenarios.len() - passed;
    json!({
        "feature": feature,
        "path": path,
        "status": if failed == 0 { "passed" } else { "failed" },
        "summary": {
            "scenarios": scenarios.len(),
            "passed": passed,
            "failed": failed,
            "steps": steps
        },
        "scenarios": scenarios.iter().map(|scenario| json!({
            "name": scenario.name,
            "tags": scenario.tags,
            "status": if scenario.passed() { "passed" } else { "failed" },
            "durationMs": scenario.duration_ms,
            "error": scenario.error,
            "steps": scenario.steps.iter().map(|step| json!({
                "keyword": step.keyword,
                "text": step.text,
                "status": step.status,
                "durationMs": step.duration_ms,
                "error": step.error
            })).collect::<Vec<_>>()
        })).collect::<Vec<_>>()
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
    let failures = scenarios
        .iter()
        .filter(|scenario| !scenario.passed())
        .count();
    let total_time = scenarios
        .iter()
        .map(|scenario| scenario.duration_ms as f64 / 1000.0)
        .sum::<f64>();
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(&format!(
        "<testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" errors=\"0\" skipped=\"0\" time=\"{total_time:.3}\">\n",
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
        if !scenario.tags.is_empty() || !scenario.steps.is_empty() {
            xml.push_str("    <properties>\n");
            for tag in &scenario.tags {
                xml.push_str(&format!(
                    "      <property name=\"tag\" value=\"{}\"/>\n",
                    xml_escape(tag)
                ));
            }
            for (index, step) in scenario.steps.iter().enumerate() {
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
        for step in &scenario.steps {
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
        let failure = scenario
            .error
            .clone()
            .or_else(|| scenario.steps.iter().find_map(|step| step.error.clone()));
        if let Some(failure) = failure {
            xml.push_str(&format!(
                "    <failure message=\"{}\">{}</failure>\n",
                xml_escape(&failure),
                xml_escape(&failure)
            ));
        }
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
        }
    }
}

pub fn human_summary(report: &RunReport) -> String {
    let mut output = format!("Feature: {}\n  {}\n", report.feature, report.path);
    for scenario in &report.scenarios {
        output.push_str(&format!(
            "  {} {} ({} ms)\n",
            if scenario.passed() { "PASS" } else { "FAIL" },
            scenario.name,
            scenario.duration_ms
        ));
        for step in &scenario.steps {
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
        "Summary: {} scenarios, {} passed, {} failed, {} ms\n",
        report.scenarios.len(),
        report.passed_scenarios(),
        report.failed_scenarios(),
        report.duration_ms
    ));
    output
}

struct Runner {
    socket: std::path::PathBuf,
    base_url: Option<Url>,
    secrets: SecretStore,
    allow_console_errors: Vec<String>,
}

impl Runner {
    fn call(&self, method: &str, params: Value) -> Result<Value, CommandError> {
        let id = format!("gherkin-{}-{}", std::process::id(), method);
        daemon_call(&self.socket, method, &params, &id)
    }

    fn create_space(&self, width: u32, height: u32) -> Result<String, CommandError> {
        let params = json!({"viewport": {"width": width, "height": height}});
        for attempt in 0..40 {
            match self.call("space.create", params.clone()) {
                Ok(created) => {
                    return created
                        .get("space")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| {
                            CommandError::new("GHERKIN_DAEMON", "space.create returned no space")
                        });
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

    fn run_scenario(&self, scenario: &ExpandedScenario) -> Result<ScenarioResult, CommandError> {
        let started = Instant::now();
        let viewport = scenario_viewport(scenario);
        let space = self.create_space(viewport.0, viewport.1)?;
        let mut steps = Vec::new();
        let mut error = None;
        for step in scenario.background.iter().chain(scenario.steps.iter()) {
            let step_started = Instant::now();
            let action = parse_step(&step.value);
            let (status, step_error) = match action {
                Ok(action) => match self.execute_step(&space, &action, step) {
                    Ok(()) => ("passed".to_string(), None),
                    Err(step_error) => ("failed".to_string(), Some(step_error)),
                },
                Err(step_error) => ("failed".to_string(), Some(step_error)),
            };
            let step_error = step_error.map(|error| {
                self.secrets.redact(&format!(
                    "line {}: {}: {}",
                    step.position.line, error.code, error.message
                ))
            });
            steps.push(StepResult {
                keyword: step.keyword.trim().to_string(),
                text: self.secrets.redact(&step.value),
                status,
                duration_ms: step_started.elapsed().as_millis() as u64,
                error: step_error.clone(),
            });
            if let Some(step_error) = step_error {
                error = Some(step_error);
                break;
            }
        }
        let close = self.call("space.close", json!({"space": space}));
        if let Err(close_error) = close {
            let message = self.secrets.redact(&format!(
                "space.close {}: {}: {}",
                space, close_error.code, close_error.message
            ));
            if error.is_none() {
                error = Some(message);
            }
        }
        Ok(ScenarioResult {
            name: self.secrets.redact(&scenario.name),
            tags: scenario.tags.clone(),
            steps,
            duration_ms: started.elapsed().as_millis() as u64,
            error,
        })
    }

    fn execute_step(
        &self,
        space: &str,
        action: &StepAction,
        _step: &Step,
    ) -> Result<(), CommandError> {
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
                self.wait_condition(space, json!({"kind": "load"}), STEP_TIMEOUT_MS)?;
            }
            StepAction::Navigate { url } => {
                let url = resolve_url(self.base_url.as_ref(), url)?;
                self.call("navigate", json!({"space": space, "url": url}))?;
                self.wait_condition(space, json!({"kind": "load"}), STEP_TIMEOUT_MS)?;
            }
            StepAction::Fill { field, value } => {
                let (reference, revision) = self.find_field(space, field)?;
                self.call(
                    "fill",
                    json!({"space": space, "ref": reference, "revision": revision, "text": value}),
                )?;
            }
            StepAction::FillSecret { field, secret } => {
                let value = self.secrets.resolve(secret)?;
                let (reference, revision) = self.find_field(space, field)?;
                self.call(
                    "fill",
                    json!({"space": space, "ref": reference, "revision": revision, "text": value}),
                )?;
            }
            StepAction::ClickButton { name } => {
                let (reference, revision) = self.find_clickable(space, name, true)?;
                self.call(
                    "click",
                    json!({"space": space, "ref": reference, "revision": revision}),
                )?;
            }
            StepAction::Click { name } => {
                let (reference, revision) = self.find_clickable(space, name, false)?;
                self.call(
                    "click",
                    json!({"space": space, "ref": reference, "revision": revision}),
                )?;
            }
            StepAction::Type { text } => {
                self.call("type", json!({"space": space, "text": text}))?;
            }
            StepAction::Press { key } => {
                self.call("press", json!({"space": space, "key": key}))?;
            }
            StepAction::See { text } => {
                self.wait_condition(
                    space,
                    json!({"kind": "text", "text": text}),
                    STEP_TIMEOUT_MS,
                )?;
            }
            StepAction::UrlContains { text } => {
                self.wait_condition(
                    space,
                    json!({"kind": "url", "url": text, "mode": "contains"}),
                    STEP_TIMEOUT_MS,
                )?;
            }
            StepAction::WaitMs { ms } => {
                std::thread::sleep(Duration::from_millis(*ms));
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

    fn wait_condition(
        &self,
        space: &str,
        condition: Value,
        timeout_ms: u64,
    ) -> Result<(), CommandError> {
        let result = self.call(
            "wait",
            json!({"space": space, "condition": condition, "timeoutMs": timeout_ms}),
        )?;
        if result.get("matched").and_then(Value::as_bool) == Some(true) {
            Ok(())
        } else {
            Err(CommandError::new("WAIT_TIMEOUT", "condition did not match"))
        }
    }

    fn snapshot_nodes(&self, space: &str) -> Result<(Vec<Value>, u64), CommandError> {
        let snapshot = self.call(
            "snapshot",
            json!({"space": space, "limit": 500, "includeValues": false}),
        )?;
        let nodes = snapshot
            .get("nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let revision = snapshot
            .get("revision")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        Ok((nodes, revision))
    }

    fn find_field(&self, space: &str, name: &str) -> Result<(String, u64), CommandError> {
        let (nodes, revision) = self.snapshot_nodes(space)?;
        let matches: Vec<&Value> = nodes
            .iter()
            .filter(|node| {
                node.get("name").and_then(Value::as_str) == Some(name)
                    && node.get("visible").and_then(Value::as_bool) == Some(true)
                    && (node.get("editable").and_then(Value::as_bool) == Some(true)
                        || matches!(
                            node.get("role").and_then(Value::as_str),
                            Some("textbox" | "searchbox" | "combobox" | "spinbutton")
                        ))
            })
            .collect();
        unique_node(matches, revision, name, "field")
    }

    fn find_clickable(
        &self,
        space: &str,
        name: &str,
        button_only: bool,
    ) -> Result<(String, u64), CommandError> {
        let (nodes, revision) = self.snapshot_nodes(space)?;
        let matches: Vec<&Value> = nodes
            .iter()
            .filter(|node| {
                node.get("name").and_then(Value::as_str) == Some(name)
                    && node.get("visible").and_then(Value::as_bool) == Some(true)
                    && (!button_only
                        || node.get("role").and_then(Value::as_str) == Some("button")
                        || node.get("tag").and_then(Value::as_str) == Some("button"))
            })
            .collect();
        unique_node(matches, revision, name, "clickable element")
    }
}

fn unique_node(
    nodes: Vec<&Value>,
    revision: u64,
    name: &str,
    label: &str,
) -> Result<(String, u64), CommandError> {
    match nodes.len() {
        0 => Err(CommandError::new(
            "ELEMENT_NOT_FOUND",
            format!("{label} {name:?} was not found"),
        )),
        1 => {
            let reference = nodes[0]
                .get("ref")
                .and_then(Value::as_str)
                .ok_or_else(|| CommandError::new("ELEMENT_NOT_FOUND", "node has no ref"))?;
            Ok((reference.to_string(), revision))
        }
        count => Err(CommandError::new(
            "AMBIGUOUS_ELEMENT",
            format!("{label} {name:?} matched {count} nodes"),
        )),
    }
}

fn scenario_viewport(scenario: &ExpandedScenario) -> (u32, u32) {
    for step in scenario.background.iter().chain(scenario.steps.iter()) {
        if let Ok(StepAction::CleanSpace { width, height }) = parse_step(&step.value) {
            return (width, height);
        }
    }
    (DEFAULT_VIEWPORT_WIDTH, DEFAULT_VIEWPORT_HEIGHT)
}

pub fn execute(options: &GherkinOptions) -> Result<RunReport, CommandError> {
    let feature = parse_feature_file(&options.feature)?;
    let scenarios = expand_feature(&feature)?;
    let filter = TagFilter::parse(&options.tags)?;
    let scenarios: Vec<ExpandedScenario> = scenarios
        .into_iter()
        .filter(|scenario| filter.matches(&scenario.tags))
        .collect();
    let secrets = SecretStore::from_cli(&options.secrets)?;
    let base_url = match options.base_url.as_deref() {
        Some(base) => {
            let url = Url::parse(base).map_err(|error| {
                CommandError::invalid_argument(format!("--base-url is invalid: {error}"))
            })?;
            if !matches!(url.scheme(), "http" | "https") {
                return Err(CommandError::invalid_argument(
                    "--base-url must use http or https",
                ));
            }
            Some(url)
        }
        None => None,
    };
    let runner = Runner {
        socket: options.socket.clone(),
        base_url,
        secrets,
        allow_console_errors: options.allow_console_errors.clone(),
    };
    let started = Instant::now();
    let mut results = Vec::new();
    for scenario in &scenarios {
        results.push(runner.run_scenario(scenario)?);
    }
    let mut report = RunReport {
        feature: feature.name,
        path: options.feature.display().to_string(),
        scenarios: results,
        duration_ms: started.elapsed().as_millis() as u64,
    };
    redact_report(&mut report, &runner.secrets);
    Ok(report)
}

pub fn run(options: &GherkinOptions) -> i32 {
    match execute(options) {
        Ok(report) => {
            print!("{}", human_summary(&report));
            if let Some(path) = &options.json_report {
                if let Err(error) = std::fs::write(
                    path,
                    serde_json::to_string_pretty(&json_report(
                        &report.feature,
                        &report.path,
                        &report.scenarios,
                    ))
                    .unwrap_or_else(|_| "{}".into()),
                ) {
                    eprintln!("GHERKIN_REPORT: {}: {error}", path.display());
                    return 2;
                }
            }
            if let Some(path) = &options.junit_report {
                if let Err(error) =
                    std::fs::write(path, junit_report(&report.feature, &report.scenarios))
                {
                    eprintln!("GHERKIN_REPORT: {}: {error}", path.display());
                    return 2;
                }
            }
            if report.passed() { 0 } else { 1 }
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
                },
                StepResult {
                    keyword: "Entonces".into(),
                    text: "falla & algo".into(),
                    status: "failed".into(),
                    duration_ms: 3,
                    error: Some("expected <x> & y".into()),
                },
            ],
            duration_ms: 5,
            error: None,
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
}
