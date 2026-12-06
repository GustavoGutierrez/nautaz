//! Spec 025 D8: Cucumber Messages (NDJSON) of a run. Envelope and field names follow the
//! official JSON Schemas of `cucumber/messages` 35.0.0 (copied as test fixtures under
//! `tests/fixtures/cucumber-messages-35.0.0/`). Ids are deterministic counters.

use super::steps::Registry;
use super::suggest;
use crate::gherkin_runner::{ExpandedScenario, ScenarioResult, StepResult};
use gherkin::{Background, Examples, Feature, LineCol, Scenario, Step, StepType};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `meta.protocolVersion`: the messages release the envelopes were validated against.
pub const PROTOCOL_VERSION: &str = "35.0.0";

/// One executed (or load-failed) pickle: the expanded scenario and its result.
pub struct PickleRun<'a> {
    pub scenario: &'a ExpandedScenario,
    pub result: &'a ScenarioResult,
}

pub struct MessageInput<'a> {
    /// The run's registry (built-in steps plus `--steps` aliases).
    pub registry: &'a Registry,
    pub uri: &'a str,
    pub source: &'a str,
    pub feature: &'a Feature,
    pub language: &'a str,
    pub pickles: Vec<PickleRun<'a>>,
    pub started: SystemTime,
    pub finished: SystemTime,
    pub success: bool,
}

#[derive(Default)]
struct Ids {
    next: u64,
    /// AST node ids by source line (steps, scenarios, example rows).
    by_line: HashMap<usize, String>,
}

impl Ids {
    fn next(&mut self) -> String {
        self.next += 1;
        self.next.to_string()
    }
    fn at(&mut self, line: usize) -> String {
        let id = self.next();
        self.by_line.insert(line, id.clone());
        id
    }
}

fn location(position: LineCol) -> Value {
    json!({"line": position.line, "column": position.col})
}

fn line_location(line: usize) -> Value {
    json!({"line": line})
}

fn timestamp(time: SystemTime) -> Value {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    json!({"seconds": since.as_secs(), "nanos": since.subsec_nanos()})
}

fn duration(ms: u64) -> Value {
    let value = Duration::from_millis(ms);
    json!({"seconds": value.as_secs(), "nanos": value.subsec_nanos()})
}

fn tags(ids: &mut Ids, names: &[String], position: LineCol) -> Value {
    Value::Array(
        names
            .iter()
            .map(|name| {
                let name = if name.starts_with('@') {
                    name.clone()
                } else {
                    format!("@{name}")
                };
                json!({"location": location(position), "name": name, "id": ids.next()})
            })
            .collect(),
    )
}

fn step_ast(ids: &mut Ids, step: &Step) -> Value {
    let mut out = json!({
        "location": location(step.position),
        "keyword": step.keyword,
        "text": step.value,
        "id": "",
    });
    if let Some(raw) = &step.docstring {
        let (content, media_type) = super::args::split_docstring(raw);
        out["docString"] = json!({
            "location": line_location(step.position.line + 1),
            "content": content,
            "delimiter": "\"\"\"",
        });
        if let Some(media_type) = media_type {
            out["docString"]["mediaType"] = json!(media_type);
        }
    }
    if let Some(table) = &step.table {
        out["dataTable"] = json!({
            "location": location(table.position),
            "rows": table.rows.iter().enumerate().map(|(index, row)| json!({
                "location": line_location(table.position.line + index),
                "cells": row.iter().map(|cell| json!({
                    "location": line_location(table.position.line + index),
                    "value": cell,
                })).collect::<Vec<_>>(),
                "id": ids.next(),
            })).collect::<Vec<_>>(),
        });
    }
    out["id"] = json!(ids.at(step.position.line));
    out
}

fn background_ast(ids: &mut Ids, background: &Background) -> Value {
    let steps: Vec<Value> = background
        .steps
        .iter()
        .map(|step| step_ast(ids, step))
        .collect();
    json!({"background": {
        "location": location(background.position),
        "keyword": background.keyword,
        "name": background.name,
        "description": background.description.clone().unwrap_or_default(),
        "steps": steps,
        "id": ids.next(),
    }})
}

fn examples_ast(ids: &mut Ids, examples: &Examples) -> Value {
    let rows = examples
        .table
        .as_ref()
        .map(|table| {
            table
                .rows
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    let line = table.position.line + index;
                    json!({
                        "location": line_location(line),
                        "cells": row.iter().map(|cell| json!({"location": line_location(line), "value": cell})).collect::<Vec<_>>(),
                        "id": ids.at(line),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut rows = rows.into_iter();
    let header = rows.next();
    let mut out = json!({
        "location": location(examples.position),
        "tags": tags(ids, &examples.tags, examples.position),
        "keyword": examples.keyword,
        "name": examples.name.clone().unwrap_or_default(),
        "description": examples.description.clone().unwrap_or_default(),
        "tableBody": rows.collect::<Vec<_>>(),
        "id": ids.next(),
    });
    if let Some(header) = header {
        out["tableHeader"] = header;
    }
    out
}

fn scenario_ast(ids: &mut Ids, scenario: &Scenario) -> Value {
    let tag_list = tags(ids, &scenario.tags, scenario.position);
    let steps: Vec<Value> = scenario
        .steps
        .iter()
        .map(|step| step_ast(ids, step))
        .collect();
    let examples: Vec<Value> = scenario
        .examples
        .iter()
        .map(|examples| examples_ast(ids, examples))
        .collect();
    json!({"scenario": {
        "location": location(scenario.position),
        "tags": tag_list,
        "keyword": scenario.keyword,
        "name": scenario.name,
        "description": scenario.description.clone().unwrap_or_default(),
        "steps": steps,
        "examples": examples,
        "id": ids.at(scenario.position.line),
    }})
}

fn gherkin_document(ids: &mut Ids, input: &MessageInput) -> Value {
    let feature = input.feature;
    let mut children: Vec<(usize, Value)> = Vec::new();
    if let Some(background) = &feature.background {
        children.push((background.position.line, background_ast(ids, background)));
    }
    for scenario in &feature.scenarios {
        children.push((scenario.position.line, scenario_ast(ids, scenario)));
    }
    for rule in &feature.rules {
        let mut rule_children = Vec::new();
        if let Some(background) = &rule.background {
            rule_children.push(background_ast(ids, background));
        }
        for scenario in &rule.scenarios {
            rule_children.push(scenario_ast(ids, scenario));
        }
        let rule_tags = tags(ids, &rule.tags, rule.position);
        children.push((
            rule.position.line,
            json!({"rule": {
                "location": location(rule.position),
                "tags": rule_tags,
                "keyword": rule.keyword,
                "name": rule.name,
                "description": rule.description.clone().unwrap_or_default(),
                "children": rule_children,
                "id": ids.next(),
            }}),
        ));
    }
    children.sort_by_key(|(line, _)| *line);
    let feature_tags = tags(ids, &feature.tags, feature.position);
    json!({
        "uri": input.uri,
        "feature": {
            "location": location(feature.position),
            "tags": feature_tags,
            "language": input.language,
            "keyword": feature.keyword,
            "name": feature.name,
            "description": feature.description.clone().unwrap_or_default(),
            "children": children.into_iter().map(|(_, child)| child).collect::<Vec<_>>(),
        },
        "comments": [],
    })
}

fn step_type(step: &Step) -> &'static str {
    match step.ty {
        StepType::Given => "Context",
        StepType::When => "Action",
        StepType::Then => "Outcome",
    }
}

fn status(result: &StepResult) -> &'static str {
    match (result.status.as_str(), result.code.as_deref()) {
        ("passed", _) => "PASSED",
        ("skipped", _) => "SKIPPED",
        (_, Some("UNKNOWN_STEP")) => "UNDEFINED",
        (_, Some("AMBIGUOUS_STEP")) => "AMBIGUOUS",
        _ => "FAILED",
    }
}

fn exception(result: &StepResult) -> Value {
    json!({"type": result.code.clone().unwrap_or_else(|| "ERROR".into()), "message": result.error})
}

/// Every envelope of a run, in emission order.
pub fn envelopes(input: &MessageInput) -> Vec<Value> {
    let mut ids = Ids::default();
    let mut out = vec![
        json!({"meta": {
            "protocolVersion": PROTOCOL_VERSION,
            "implementation": {"name": "nautaz", "version": env!("CARGO_PKG_VERSION")},
            "runtime": {"name": "rust"},
            "os": {"name": std::env::consts::OS},
            "cpu": {"name": std::env::consts::ARCH},
        }}),
        json!({"source": {
            "uri": input.uri,
            "data": input.source,
            "mediaType": "text/x.cucumber.gherkin+plain",
        }}),
    ];
    let document = gherkin_document(&mut ids, input);
    out.push(json!({"gherkinDocument": document}));

    // Pickles.
    struct PickleIds {
        pickle: String,
        steps: Vec<String>,
    }
    let mut pickle_ids = Vec::new();
    for run in &input.pickles {
        let scenario = run.scenario;
        let pickle = ids.next();
        let row_id = scenario
            .example_row_line
            .and_then(|line| ids.by_line.get(&line).cloned());
        let mut ast = vec![ids.by_line.get(&scenario.line).cloned().unwrap_or_default()];
        ast.extend(row_id.clone());
        let mut step_ids = Vec::new();
        let steps: Vec<Value> = scenario
            .background
            .iter()
            .chain(scenario.steps.iter())
            .map(|step| {
                let id = ids.next();
                step_ids.push(id.clone());
                let mut node = vec![ids.by_line.get(&step.position.line).cloned().unwrap_or_default()];
                if scenario.steps.iter().any(|own| std::ptr::eq(own, step)) {
                    node.extend(row_id.clone());
                }
                let mut pickle_step = json!({
                    "astNodeIds": node,
                    "id": id,
                    "type": step_type(step),
                    "text": step.value,
                });
                if let Some(raw) = &step.docstring {
                    let (content, media_type) = super::args::split_docstring(raw);
                    pickle_step["argument"] = json!({"docString": {"content": content}});
                    if let Some(media_type) = media_type {
                        pickle_step["argument"]["docString"]["mediaType"] = json!(media_type);
                    }
                } else if let Some(table) = &step.table {
                    pickle_step["argument"] = json!({"dataTable": {"rows": table.rows.iter().map(|row| json!({
                        "cells": row.iter().map(|cell| json!({"value": cell})).collect::<Vec<_>>()
                    })).collect::<Vec<_>>()}});
                }
                pickle_step
            })
            .collect();
        out.push(json!({"pickle": {
            "id": pickle,
            "uri": input.uri,
            "location": line_location(scenario.line),
            "name": run.result.name,
            "language": input.language,
            "steps": steps,
            "tags": scenario.tags.iter().map(|tag| json!({"name": tag, "astNodeId": ast[0]})).collect::<Vec<_>>(),
            "astNodeIds": ast,
        }}));
        pickle_ids.push(PickleIds {
            pickle,
            steps: step_ids,
        });
    }

    // Step definitions: the whole registry, ids `id/lang/n`.
    let mut definition_ids: HashMap<String, Vec<String>> = HashMap::new();
    let registry = input.registry;
    for (index, def) in registry.defs.iter().enumerate() {
        let key = format!("{}/{}", def.id, def.lang.as_str());
        let id = format!("{key}/{index}");
        definition_ids.entry(key).or_default().push(id.clone());
        // Spec 031 R1: an alias points at its steps file and line.
        let reference = match def
            .alias
            .map(|alias| registry.aliases[alias].source.as_str())
        {
            Some(source) => {
                let (uri, line) = source.rsplit_once(':').unwrap_or((source, "1"));
                json!({"uri": uri, "location": {"line": line.parse::<u64>().unwrap_or(1)}})
            }
            None => json!({"uri": "nautaz:gherkin/steps"}),
        };
        out.push(json!({"stepDefinition": {
            "id": id,
            "pattern": {"source": def.expression, "type": "CUCUMBER_EXPRESSION"},
            "sourceReference": reference,
        }}));
    }

    let run_id = ids.next();
    out.push(json!({"testRunStarted": {"timestamp": timestamp(input.started), "id": run_id}}));

    let mut case_ids = Vec::new();
    let mut case_step_ids: Vec<Vec<String>> = Vec::new();
    for (run, pickle) in input.pickles.iter().zip(&pickle_ids) {
        let case = ids.next();
        let mut step_ids = Vec::new();
        let test_steps: Vec<Value> = run
            .result
            .steps
            .iter()
            .zip(&pickle.steps)
            .map(|(step, pickle_step)| {
                let definitions: Vec<String> = step
                    .definitions
                    .iter()
                    .flat_map(|key| definition_ids.get(key).cloned().unwrap_or_default())
                    .collect();
                let id = ids.next();
                step_ids.push(id.clone());
                let mut test_step = json!({
                    "id": id,
                    "pickleStepId": pickle_step,
                    "stepDefinitionIds": definitions,
                });
                if definitions_len(step) == 1 {
                    test_step["stepMatchArgumentsLists"] = json!([{
                        "stepMatchArguments": step.captures.iter().map(|(name, capture)| json!({
                            "group": {"start": capture.start, "value": capture.value, "children": []},
                            "parameterTypeName": name,
                        })).collect::<Vec<_>>()
                    }]);
                }
                test_step
            })
            .collect();
        out.push(json!({"testCase": {
            "id": case,
            "pickleId": pickle.pickle,
            "testSteps": test_steps,
            "testRunStartedId": run_id,
        }}));
        case_ids.push(case);
        case_step_ids.push(step_ids);
    }

    let mut clock = input.started;
    for (((run, case), pickle), test_step_ids) in input
        .pickles
        .iter()
        .zip(&case_ids)
        .zip(&pickle_ids)
        .zip(&case_step_ids)
    {
        let started = ids.next();
        out.push(json!({"testCaseStarted": {
            "attempt": 0, "id": started, "testCaseId": case, "timestamp": timestamp(clock),
        }}));
        for ((step, test_step), pickle_step) in run
            .result
            .steps
            .iter()
            .zip(test_step_ids)
            .zip(&pickle.steps)
        {
            out.push(json!({"testStepStarted": {
                "testCaseStartedId": started, "testStepId": test_step, "timestamp": timestamp(clock),
            }}));
            clock += Duration::from_millis(step.duration_ms);
            let mut result =
                json!({"duration": duration(step.duration_ms), "status": status(step)});
            if let Some(error) = &step.error {
                result["message"] = json!(error);
                if status(step) == "FAILED" {
                    result["exception"] = exception(step);
                }
            }
            if status(step) == "UNDEFINED" {
                let snippets: Vec<Value> = step
                    .details
                    .as_ref()
                    .and_then(|details| details["suggestions"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|suggestion| suggestion["template"].as_str())
                    .map(|code| json!({"language": "gherkin", "code": code}))
                    .collect();
                let snippets = if snippets.is_empty() {
                    suggest::suggest(
                        &step.text,
                        &registry.defs,
                        1,
                    )
                    .iter()
                    .map(|suggestion| json!({"language": "gherkin", "code": suggestion.template}))
                    .collect()
                } else {
                    snippets
                };
                if !snippets.is_empty() {
                    out.push(json!({"suggestion": {
                        "id": ids.next(), "pickleStepId": pickle_step, "snippets": snippets,
                    }}));
                }
            }
            out.push(json!({"testStepFinished": {
                "testCaseStartedId": started, "testStepId": test_step,
                "testStepResult": result, "timestamp": timestamp(clock),
            }}));
        }
        out.push(json!({"testCaseFinished": {
            "testCaseStartedId": started, "timestamp": timestamp(clock), "willBeRetried": false,
        }}));
    }
    let finished = input.finished.max(clock);
    out.push(json!({"testRunFinished": {
        "success": input.success, "timestamp": timestamp(finished), "testRunStartedId": run_id,
    }}));
    out
}

fn definitions_len(step: &StepResult) -> usize {
    step.definitions.len()
}

/// One envelope per line, each passed through `redact` (secret values by value).
pub fn to_ndjson(envelopes: &[Value], redact: impl Fn(&Value) -> Value) -> String {
    let mut out = String::new();
    for envelope in envelopes {
        out.push_str(&serde_json::to_string(&redact(envelope)).unwrap_or_else(|_| "{}".into()));
        out.push('\n');
    }
    out
}
