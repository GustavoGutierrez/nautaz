//! Spec 031 R1: declarative step aliases. A project file (`--steps FILE`,
//! `nautaz.steps/v1`) names new phrases as Cucumber Expressions with the registry's typed
//! parameters; each alias expands to existing steps written as phrases, with `{1}`, `{2}`…
//! replaced by the captured parameter text. No code, no shell, one level (an alias cannot
//! call another alias). Errors are `INVALID_STEPS_FILE` with `file:line`.

use super::args::StepArgument;
use super::expr::{self, Capture};
use super::params;
use super::steps::Lang;
use nautaz_protocol::CommandError;
use serde_json::{Map, Value};

/// The `schema` value of a steps file.
pub const STEPS_SCHEMA: &str = "nautaz.steps/v1";
pub const MAX_STEPS_FILE_BYTES: usize = 1 << 20;
pub const MAX_ALIASES: usize = 256;
pub const MAX_ALIAS_STEPS: usize = 32;
pub const MAX_ALIAS_ID_CHARS: usize = 64;

fn object<'a>(
    value: &'a Value,
    allowed: &[&str],
    what: &str,
    source: &str,
) -> Result<&'a Map<String, Value>, CommandError> {
    let Value::Object(map) = value else {
        return Err(steps_error(source, format!("{what} must be a JSON object")));
    };
    if let Some(unknown) = map.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(steps_error(
            source,
            format!(
                "unknown field {unknown:?} in {what}; allowed: {}",
                allowed.join(", ")
            ),
        ));
    }
    Ok(map)
}

fn string_field(
    map: &Map<String, Value>,
    key: &str,
    what: &str,
    source: &str,
) -> Result<Option<String>, CommandError> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(steps_error(
            source,
            format!("{what}.{key} must be a string"),
        )),
    }
}

fn required(
    map: &Map<String, Value>,
    key: &str,
    what: &str,
    source: &str,
) -> Result<String, CommandError> {
    string_field(map, key, what, source)?
        .ok_or_else(|| steps_error(source, format!("{what} needs {key:?}")))
}

fn sub_step(value: &Value, source: &str) -> Result<SubStep, CommandError> {
    if let Value::String(text) = value {
        return Ok(SubStep {
            text: text.clone(),
            argument: None,
        });
    }
    let what = "a step";
    let map = object(
        value,
        &["text", "dataTable", "docString", "mediaType"],
        what,
        source,
    )?;
    let text = required(map, "text", what, source)?;
    let table = match map.get("dataTable") {
        None => None,
        Some(Value::Array(rows)) => Some(
            rows.iter()
                .map(|row| match row {
                    Value::Array(cells) => cells
                        .iter()
                        .map(|cell| match cell {
                            Value::String(cell) => Ok(cell.clone()),
                            _ => Err(()),
                        })
                        .collect::<Result<Vec<_>, _>>(),
                    _ => Err(()),
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(|()| steps_error(source, "dataTable must be an array of string arrays"))?,
        ),
        Some(_) => {
            return Err(steps_error(
                source,
                "dataTable must be an array of string arrays",
            ));
        }
    };
    let doc_string = string_field(map, "docString", what, source)?;
    let media_type = string_field(map, "mediaType", what, source)?;
    let argument = match (table, doc_string) {
        (Some(_), Some(_)) => {
            return Err(steps_error(
                source,
                "a step takes a dataTable or a docString, not both",
            ));
        }
        (Some(rows), None) => Some(StepArgument::Table(rows)),
        (None, Some(content)) => Some(StepArgument::DocString {
            content,
            media_type,
        }),
        (None, None) => None,
    };
    Ok(SubStep { text, argument })
}

/// One sub-step template: a phrase with `{N}` placeholders and an optional argument whose
/// cells/content may also hold placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubStep {
    pub text: String,
    pub argument: Option<StepArgument>,
}

/// A parsed alias.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alias {
    pub id: String,
    pub lang: Lang,
    pub expression: String,
    pub description: Option<String>,
    pub steps: Vec<SubStep>,
    /// `file:line` of the alias (its `expression`).
    pub source: String,
    /// Number of parameters of `expression`.
    pub params: usize,
}

pub fn steps_error(source: &str, message: impl std::fmt::Display) -> CommandError {
    CommandError::new("INVALID_STEPS_FILE", format!("{source}: {message}"))
}

/// 1-based line of byte offset `at`.
fn line_at(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].matches('\n').count() + 1
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
        && id.chars().count() <= MAX_ALIAS_ID_CHARS
}

/// `{N}` placeholders of a template (1-based), in order.
pub fn placeholders(template: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end)
                if !after[..end].is_empty() && after[..end].bytes().all(|b| b.is_ascii_digit()) =>
            {
                found.push(after[..end].parse().unwrap_or(usize::MAX));
                rest = &after[end + 1..];
            }
            _ => rest = after,
        }
    }
    found
}

/// Replace every `{N}` with `values[N-1]`.
pub fn substitute(template: &str, values: &[String]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end)
                if !after[..end].is_empty() && after[..end].bytes().all(|b| b.is_ascii_digit()) =>
            {
                let index: usize = after[..end].parse().unwrap_or(usize::MAX);
                match index.checked_sub(1).and_then(|index| values.get(index)) {
                    Some(value) => out.push_str(value),
                    None => out.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

impl SubStep {
    fn templates(&self) -> Vec<&str> {
        let mut all = vec![self.text.as_str()];
        match &self.argument {
            Some(StepArgument::Table(rows)) => {
                all.extend(rows.iter().flatten().map(String::as_str));
            }
            Some(StepArgument::DocString { content, .. }) => all.push(content),
            None => {}
        }
        all
    }

    /// The sub-step with its placeholders filled: `in_text` for the phrase (a `{string}`
    /// keeps its quotes), `plain` for table cells and DocString content.
    pub fn instantiate(
        &self,
        in_text: &[String],
        plain: &[String],
    ) -> (String, Option<StepArgument>) {
        let argument = self.argument.as_ref().map(|argument| match argument {
            StepArgument::Table(rows) => StepArgument::Table(
                rows.iter()
                    .map(|row| row.iter().map(|cell| substitute(cell, plain)).collect())
                    .collect(),
            ),
            StepArgument::DocString {
                content,
                media_type,
            } => StepArgument::DocString {
                content: substitute(content, plain),
                media_type: media_type.clone(),
            },
        });
        (substitute(&self.text, in_text), argument)
    }
}

/// The parameter as written in the step (`{string}` with its quotes) and as plain text.
pub fn capture_texts(kind: &str, capture: &Capture) -> (String, String) {
    if kind == "string" {
        let quote = if capture.single_quoted { '\'' } else { '"' };
        let plain = match params::convert(kind, capture) {
            Ok(params::Arg::Text(text)) => text,
            _ => capture.value.clone(),
        };
        (format!("{quote}{}{quote}", capture.value), plain)
    } else {
        // `{secret}`/`{key}` may be quoted in the step; cells and DocStrings get the name.
        let raw = capture.value.as_str();
        let plain = ['"', '\'']
            .iter()
            .find_map(|quote| raw.strip_prefix(*quote)?.strip_suffix(*quote))
            .unwrap_or(raw);
        (capture.value.clone(), plain.to_string())
    }
}

/// Example parameter texts of an alias expression (load-time check of its sub-steps).
pub fn example_texts(expression: &str, lang: Lang) -> (Vec<String>, Vec<String>) {
    expr::parameter_names(expression)
        .iter()
        .map(|name| {
            let example = params::param_type(name).map_or("x", |param| match lang {
                Lang::En => param.example_en,
                Lang::Es => param.example_es,
            });
            let plain = example.trim_matches('"').to_string();
            (example.to_string(), plain)
        })
        .unzip()
}

/// Parse and check a steps file (structure, ids, expressions, placeholders, limits). The
/// sub-steps are checked against the registry by `Registry::with_aliases`.
pub fn parse_steps_file(text: &str, path: &str) -> Result<Vec<Alias>, CommandError> {
    if text.len() > MAX_STEPS_FILE_BYTES {
        return Err(steps_error(
            path,
            format!("the file exceeds {MAX_STEPS_FILE_BYTES} bytes"),
        ));
    }
    let doc: Value = serde_json::from_str(text).map_err(|error| {
        steps_error(
            &format!("{path}:{}", error.line()),
            format!("invalid JSON: {error}"),
        )
    })?;
    let root = object(&doc, &["schema", "steps"], "the steps file", path)?;
    let schema = required(root, "schema", "the steps file", path)?;
    if schema != STEPS_SCHEMA {
        return Err(steps_error(
            path,
            format!("schema must be {STEPS_SCHEMA:?}, got {schema:?}"),
        ));
    }
    let Some(Value::Array(entries)) = root.get("steps") else {
        return Err(steps_error(path, "\"steps\" must be an array of aliases"));
    };
    if entries.len() > MAX_ALIASES {
        return Err(steps_error(path, format!("at most {MAX_ALIASES} aliases")));
    }
    let custom = params::custom_regexes();
    let mut cursor = 0;
    let mut aliases: Vec<Alias> = Vec::new();
    for entry in entries {
        let expression = entry
            .get("expression")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let needle = serde_json::to_string(expression).unwrap_or_default();
        let line = match text[cursor..]
            .find(&format!(": {needle}"))
            .or_else(|| text[cursor..].find(&needle))
        {
            Some(found) => {
                let at = cursor + found;
                cursor = at + needle.len();
                line_at(text, at)
            }
            None => line_at(text, cursor),
        };
        let source = format!("{path}:{line}");
        let what = "an alias";
        let map = object(
            entry,
            &["id", "lang", "expression", "description", "steps"],
            what,
            &source,
        )?;
        let id = required(map, "id", what, &source)?;
        let expression = required(map, "expression", what, &source)?;
        let description = string_field(map, "description", what, &source)?;
        if !valid_id(&id) {
            return Err(steps_error(
                &source,
                format!(
                    "invalid alias id {id:?}: use [a-z0-9][a-z0-9._-]*, at most {MAX_ALIAS_ID_CHARS} chars"
                ),
            ));
        }
        let lang = match string_field(map, "lang", what, &source)?.as_deref() {
            None | Some("en") => Lang::En,
            Some("es") => Lang::Es,
            Some(other) => {
                return Err(steps_error(
                    &source,
                    format!("lang must be \"en\" or \"es\", got {other:?}"),
                ));
            }
        };
        if aliases
            .iter()
            .any(|known| known.id == id && known.lang == lang)
        {
            return Err(steps_error(
                &source,
                format!("duplicate alias {id:?} ({})", lang.as_str()),
            ));
        }
        let compiled =
            expr::compile(&expression, &custom).map_err(|error| steps_error(&source, error))?;
        let count = compiled.params().len();
        let Some(Value::Array(raw_steps)) = map.get("steps") else {
            return Err(steps_error(
                &source,
                format!("alias {id:?} needs \"steps\": an array"),
            ));
        };
        if raw_steps.is_empty() || raw_steps.len() > MAX_ALIAS_STEPS {
            return Err(steps_error(
                &source,
                format!("alias {id:?} needs 1..={MAX_ALIAS_STEPS} steps"),
            ));
        }
        let steps: Vec<SubStep> = raw_steps
            .iter()
            .map(|step| sub_step(step, &source))
            .collect::<Result<_, _>>()?;
        for (number, step) in steps.iter().enumerate() {
            for template in step.templates() {
                if let Some(bad) = placeholders(template)
                    .into_iter()
                    .find(|n| *n == 0 || *n > count)
                {
                    return Err(steps_error(
                        &source,
                        format!(
                            "alias {:?} step {}: {{{bad}}} is out of range (the expression has {count} parameter(s))",
                            id,
                            number + 1
                        ),
                    ));
                }
            }
        }
        aliases.push(Alias {
            id,
            lang,
            expression,
            description,
            steps,
            source,
            params: count,
        });
    }
    Ok(aliases)
}

#[cfg(test)]
mod tests {
    use super::super::steps::{Registry, StepAction};
    use super::*;
    use serde_json::json;

    pub(crate) const LOGIN: &str = r#"{
  "schema": "nautaz.steps/v1",
  "steps": [
    {
      "id": "login.as",
      "lang": "en",
      "expression": "I log in as {string} with secret {secret}",
      "description": "Open the login page and sign in",
      "steps": [
        "the fixture app at \"/login\"",
        "I fill \"Usuario\" with {1}",
        "I fill \"Clave\" with secret {2}",
        "I click the button \"Entrar\""
      ]
    },
    {
      "id": "login.as",
      "lang": "es",
      "expression": "inicio sesión como {string} con el secreto {secret}",
      "steps": [
        "la aplicación de fixture en \"/login\"",
        "completo el campo \"Usuario\" con {1}",
        {"text": "completo el formulario:", "dataTable": [["Campo", "Secreto"], ["Clave", "{2}"]]},
        "pulso el botón \"Entrar\""
      ]
    }
  ]
}"#;

    fn registry(text: &str) -> Result<Registry, CommandError> {
        Registry::with_aliases(parse_steps_file(text, "steps.nautaz.json")?)
    }

    #[test]
    fn s031_r1_aliases_parse_compile_and_expand_with_substituted_parameters() {
        let aliases = parse_steps_file(LOGIN, "steps.nautaz.json").unwrap();
        assert_eq!(aliases.len(), 2);
        assert_eq!(aliases[0].source, "steps.nautaz.json:7");
        assert_eq!(aliases[1].source, "steps.nautaz.json:19");
        assert_eq!(aliases[0].params, 2);
        let registry = registry(LOGIN).unwrap();
        let resolved = registry
            .resolve("I log in as 'ana \\'x\\'' with secret PASSWORD", None)
            .unwrap();
        assert_eq!(resolved.def.id, "login.as");
        let StepAction::Alias { id, steps } = resolved.action else {
            panic!("alias action expected");
        };
        assert_eq!(id, "login.as");
        let texts: Vec<&str> = steps.iter().map(|step| step.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "the fixture app at \"/login\"",
                "I fill \"Usuario\" with 'ana \\'x\\''",
                "I fill \"Clave\" with secret PASSWORD",
                "I click the button \"Entrar\""
            ]
        );
        assert_eq!(
            steps[1].action,
            StepAction::Fill {
                field: "Usuario".into(),
                value: "ana 'x'".into()
            }
        );
        assert_eq!(
            steps[2].action,
            StepAction::FillSecret {
                field: "Clave".into(),
                secret: "PASSWORD".into()
            }
        );
        let spanish = registry
            .resolve(
                "inicio sesión como \"ana\" con el secreto \"pass word\"",
                None,
            )
            .unwrap();
        let StepAction::Alias { steps, .. } = spanish.action else {
            panic!("alias action expected");
        };
        let StepAction::FormFill { rows } = &steps[2].action else {
            panic!("form fill expected");
        };
        assert_eq!(rows[0].field, "Clave");
        assert_eq!(
            rows[0].value,
            super::super::args::FormValue::Secret("PASS_WORD".into())
        );
        // Built-in steps still resolve; a bad value in a sub-step fails at resolve time.
        assert!(registry.resolve("I see \"x\"", None).is_ok());
        let bad = parse_steps_file(
            r#"{"schema": "nautaz.steps/v1", "steps": [
  {"id": "count", "expression": "I count {int} buttons", "steps": ["I see {1} elements with role button"]}
]}"#,
            "f.json",
        )
        .and_then(Registry::with_aliases)
        .unwrap();
        assert!(bad.resolve("I count 2 buttons", None).is_ok());
        let error = bad
            .resolve("I count -1 buttons", None)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(error.code, "INVALID_STEP_PARAMETER");
        assert!(
            error.message.contains("alias \"count\" step 1"),
            "{}",
            error.message
        );
        assert!(registry.overlaps_with_aliases().is_empty());
    }

    #[test]
    fn s031_r1_aliases_are_listed_and_suggested() {
        let registry = registry(LOGIN).unwrap();
        let list = registry.list();
        let steps = list["steps"].as_array().unwrap();
        assert_eq!(steps.len(), super::super::steps::definitions().len() + 2);
        let alias = steps.iter().find(|step| step["id"] == "login.as").unwrap();
        assert_eq!(alias["alias"], true);
        assert_eq!(alias["source"], "steps.nautaz.json:7");
        assert_eq!(alias["params"], json!(["string", "secret"]));
        assert_eq!(alias["steps"][1], "I fill \"Usuario\" with {1}");
        assert_eq!(alias["description"], "Open the login page and sign in");
        let suggestions =
            super::super::suggest::suggest("I log in as \"ana\" with secret", &registry.defs, 1);
        assert_eq!(suggestions[0].id, "login.as");
        assert_eq!(
            suggestions[0].template,
            "I log in as \"ana\" with secret {secret}"
        );
    }

    #[test]
    fn s031_r1_steps_file_errors_name_file_and_line() {
        let alias = |id: &str, expression: &str, steps: &str| {
            format!(
                "{{\n  \"schema\": \"nautaz.steps/v1\",\n  \"steps\": [\n    {{\"id\": \"{id}\",\n     \"expression\": {},\n     \"steps\": {steps}}}\n  ]\n}}",
                serde_json::to_string(expression).unwrap()
            )
        };
        let cases: Vec<(String, &str)> = vec![
            (
                "{\n  \"schema\": \"nautaz.steps/v1\",\n  \"steps\": [ oops ]\n}".into(),
                "f.json:3: invalid JSON",
            ),
            (
                "{\"schema\": \"nautaz.steps/v2\", \"steps\": []}".into(),
                "f.json: schema must be",
            ),
            (
                alias("Login", "I log in", "[\"I see \\\"x\\\"\"]"),
                "f.json:5: invalid alias id",
            ),
            (
                alias("login", "I log in {colour}", "[\"I see \\\"x\\\"\"]"),
                "f.json:5: invalid expression",
            ),
            (
                alias("login", "I log in as {string}", "[\"I see {2}\"]"),
                "{2} is out of range",
            ),
            (alias("login", "I log in", "[]"), "needs 1..=32 steps"),
            (
                alias("login", "I log in", "[\"I teleport\"]"),
                "f.json:5: alias \"login\" step 1: UNKNOWN_STEP",
            ),
            (
                alias(
                    "login",
                    "I log in",
                    "[{\"text\": \"I see \\\"x\\\"\", \"dataTable\": [[\"a\"]]}]",
                ),
                "UNEXPECTED_STEP_ARGUMENT",
            ),
            (
                alias("login", "I log in", "[\"I fill the form:\"]"),
                "MISSING_STEP_ARGUMENT",
            ),
            (
                alias("typing", "I type {string}", "[\"I see {1}\"]"),
                "f.json:5: alias \"typing\" overlaps",
            ),
            (
                alias("login", "I log in with {int}", "[\"I see {1}\"]"),
                "step 1: UNKNOWN_STEP",
            ),
        ];
        for (text, wanted) in cases {
            let error = parse_steps_file(&text, "f.json")
                .and_then(Registry::with_aliases)
                .map(|_| ())
                .unwrap_err();
            assert_eq!(error.code, "INVALID_STEPS_FILE", "{text}");
            assert!(
                error.message.contains(wanted),
                "{wanted:?} not in {:?}",
                error.message
            );
        }
        let duplicate = r#"{"schema": "nautaz.steps/v1", "steps": [
  {"id": "a", "expression": "I do a", "steps": ["I see \"a\""]},
  {"id": "a", "expression": "I do b", "steps": ["I see \"b\""]}
]}"#;
        assert!(
            parse_steps_file(duplicate, "f.json")
                .unwrap_err()
                .message
                .contains("f.json:3: duplicate alias")
        );
        let nested = r#"{"schema": "nautaz.steps/v1", "steps": [
  {"id": "a", "expression": "I do a", "steps": ["I see \"a\""]},
  {"id": "b", "expression": "I do b", "steps": ["I do a"]}
]}"#;
        let error = registry(nested).unwrap_err();
        assert!(
            error
                .message
                .contains(":3: alias \"b\" step 1: calls the alias \"a\""),
            "{}",
            error.message
        );
        let clash = r#"{"schema": "nautaz.steps/v1", "steps": [
  {"id": "a", "expression": "I do {string}", "steps": ["I see {1}"]},
  {"id": "b", "expression": "I do {word}", "steps": ["I see \"b\""]}
]}"#;
        let error = registry(clash).unwrap_err();
        assert!(error.message.contains("overlaps"), "{}", error.message);
        let unknown_field = r#"{"schema": "nautaz.steps/v1", "steps": [
  {"id": "a", "expression": "I do a", "run": "rm -rf /", "steps": ["I see \"a\""]}
]}"#;
        assert!(
            parse_steps_file(unknown_field, "f.json")
                .unwrap_err()
                .message
                .contains("unknown field")
        );
    }

    #[test]
    fn s031_r1_placeholders_and_substitution() {
        assert_eq!(placeholders("a {1} b {12} {x} {} {2"), [1, 12]);
        assert_eq!(
            substitute("say {1} to {2}, {3} {x}", &["\"hi\"".into(), "Ana".into()]),
            "say \"hi\" to Ana, {3} {x}"
        );
    }
}
