//! Spec 025 D5: step arguments. A DataTable or DocString always means something: the
//! step definition declares which one it takes, and its content is validated before the
//! scenario runs. Nothing is ignored.

use super::params::canonical_secret_name;
use nautaz_protocol::{Command, CommandError, MAX_PLAN_STEPS};
use serde_json::{Map, Value, json};

/// Rows of a form table / rows table (same bound as a `plan`).
pub const MAX_TABLE_ROWS: usize = MAX_PLAN_STEPS;
/// Bytes of a DocString.
pub const MAX_DOCSTRING_BYTES: usize = 65_536;

/// What a step definition accepts after its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    None,
    Table,
    DocString,
}

impl ArgKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Table => "dataTable",
            Self::DocString => "docString",
        }
    }
}

/// The argument attached to a step in the feature file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepArgument {
    Table(Vec<Vec<String>>),
    DocString {
        content: String,
        media_type: Option<String>,
    },
}

impl StepArgument {
    pub fn kind(&self) -> ArgKind {
        match self {
            Self::Table(_) => ArgKind::Table,
            Self::DocString { .. } => ArgKind::DocString,
        }
    }

    /// From a parsed step. `gherkin` 0.16 keeps a fence's media type (```` ```json ````)
    /// as the first line of the raw DocString; it is split off here.
    pub fn from_step(step: &gherkin::Step) -> Option<Self> {
        if let Some(raw) = &step.docstring {
            let (content, media_type) = split_docstring(raw);
            return Some(Self::DocString {
                content,
                media_type,
            });
        }
        step.table
            .as_ref()
            .map(|table| Self::Table(table.rows.clone()))
    }
}

fn dedent(lines: &[&str]) -> String {
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| line.get(indent..).unwrap_or("").trim_end_matches('\r'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `(content, media type)` of a raw `gherkin` 0.16 DocString.
pub fn split_docstring(raw: &str) -> (String, Option<String>) {
    let (media_type, body) = match raw.strip_prefix('\n') {
        Some(body) => (None, body),
        None => match raw.split_once('\n') {
            Some((first, body)) => {
                let first = first.trim();
                ((!first.is_empty()).then(|| first.to_string()), body)
            }
            None => (None, raw),
        },
    };
    let body = body.strip_suffix('\n').unwrap_or(body);
    let lines: Vec<&str> = body.split('\n').collect();
    (dedent(&lines), media_type)
}

fn table_error(message: impl Into<String>) -> CommandError {
    CommandError::new("INVALID_STEP_TABLE", message)
}

fn docstring_error(message: impl Into<String>) -> CommandError {
    CommandError::new("INVALID_STEP_DOCSTRING", message)
}

/// The value of one form row: literal text or a secret name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormValue {
    Text(String),
    Secret(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormRow {
    pub field: String,
    pub value: FormValue,
}

fn header(row: &[String]) -> Option<bool> {
    let cells: Vec<String> = row.iter().map(|cell| cell.trim().to_lowercase()).collect();
    match cells.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["field", "value"] | ["campo", "valor"] => Some(false),
        ["field", "secret"] | ["campo", "secreto"] => Some(true),
        _ => None,
    }
}

/// `I fill the form:` — two columns, optional header `| field | value |` (or
/// `| field | secret |`: the second column names secrets). Spanish headers too.
pub fn form_rows(rows: &[Vec<String>]) -> Result<Vec<FormRow>, CommandError> {
    let (secret, body) = match rows.first().and_then(|row| header(row)) {
        Some(secret) => (secret, &rows[1..]),
        None => (false, rows),
    };
    if body.is_empty() {
        return Err(table_error("the form table has no rows"));
    }
    if body.len() > MAX_TABLE_ROWS {
        return Err(table_error(format!(
            "the form table has {} rows (maximum {MAX_TABLE_ROWS})",
            body.len()
        )));
    }
    body.iter()
        .enumerate()
        .map(|(index, row)| {
            let [field, value] = row.as_slice() else {
                return Err(table_error(format!(
                    "form row {} must have 2 columns (field, value), has {}",
                    index + 1,
                    row.len()
                )));
            };
            if field.trim().is_empty() {
                return Err(table_error(format!(
                    "form row {} has an empty field",
                    index + 1
                )));
            }
            let value = if secret {
                let name = canonical_secret_name(value);
                if name.trim_matches('_').is_empty() {
                    return Err(table_error(format!(
                        "form row {} has an invalid secret name",
                        index + 1
                    )));
                }
                FormValue::Secret(name)
            } else {
                FormValue::Text(value.clone())
            };
            Ok(FormRow {
                field: field.trim().to_string(),
                value,
            })
        })
        .collect()
}

/// `I see the rows:` — every table row is one expected page row; each needs a cell.
pub fn expected_rows(rows: &[Vec<String>]) -> Result<Vec<Vec<String>>, CommandError> {
    if rows.is_empty() {
        return Err(table_error("the rows table is empty"));
    }
    if rows.len() > MAX_TABLE_ROWS {
        return Err(table_error(format!(
            "the rows table has {} rows (maximum {MAX_TABLE_ROWS})",
            rows.len()
        )));
    }
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let cells: Vec<String> = row
                .iter()
                .map(|cell| cell.trim().to_string())
                .filter(|cell| !cell.is_empty())
                .collect();
            if cells.is_empty() {
                Err(table_error(format!("row {} has no text", index + 1)))
            } else {
                Ok(cells)
            }
        })
        .collect()
}

/// `I type:` — the DocString text, bounded.
pub fn typed_text(content: &str) -> Result<String, CommandError> {
    if content.is_empty() {
        return Err(docstring_error("the DocString is empty"));
    }
    if content.len() > MAX_DOCSTRING_BYTES {
        return Err(docstring_error(format!(
            "the DocString exceeds {MAX_DOCSTRING_BYTES} bytes"
        )));
    }
    Ok(content.to_string())
}

/// `I run the plan:` — JSON with `steps` (and optional `variables`, `deadlineMs`,
/// `stopOnError`), validated with the plan contract. `space`/`lease` belong to the runner.
pub fn plan_params(
    content: &str,
    media_type: Option<&str>,
) -> Result<Map<String, Value>, CommandError> {
    if let Some(media_type) = media_type
        && media_type != "json"
    {
        return Err(docstring_error(format!(
            "the plan DocString must be JSON (```json), not {media_type:?}"
        )));
    }
    if content.len() > MAX_DOCSTRING_BYTES {
        return Err(docstring_error(format!(
            "the DocString exceeds {MAX_DOCSTRING_BYTES} bytes"
        )));
    }
    let value: Value = serde_json::from_str(content)
        .map_err(|error| docstring_error(format!("the plan is not valid JSON: {error}")))?;
    let Value::Object(params) = value else {
        return Err(docstring_error("the plan must be a JSON object with steps"));
    };
    for key in ["space", "lease"] {
        if params.contains_key(key) {
            return Err(docstring_error(format!(
                "the plan must not set {key:?}: the runner sets it"
            )));
        }
    }
    // Spec 031 R4: `secret_*` variables come only from `--secret`/`NAUTAZ_SECRET_<NAME>`.
    if let Some(Value::Object(variables)) = params.get("variables")
        && let Some(name) = variables.keys().find(|name| {
            name.to_ascii_lowercase()
                .starts_with(SECRET_VARIABLE_PREFIX)
        })
    {
        return Err(docstring_error(format!(
            "the plan must not set the secret variable {name:?}: use ${{{name}}} and \
             --secret/NAUTAZ_SECRET_<NAME>"
        )));
    }
    let mut checked = params.clone();
    checked.insert("space".into(), json!("gherkin"));
    let refs = plan_secret_refs(&checked);
    if let Some((variable, _)) = refs
        .iter()
        .find(|(_, secret)| secret.trim_matches('_').is_empty())
    {
        return Err(docstring_error(format!(
            "invalid secret placeholder ${{{variable}}}: name the secret, e.g. ${{secret_PASSWORD}}"
        )));
    }
    if !refs.is_empty() {
        // Validate with stand-in values: the real ones are resolved when the step runs.
        let variables = checked
            .entry("variables")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(variables) = variables {
            for (variable, _) in &refs {
                variables.insert(variable.clone(), json!("secret"));
            }
        }
    }
    let command: Command = serde_json::from_value(json!({"method": "plan", "params": checked}))
        .map_err(|error| docstring_error(format!("invalid plan: {error}")))?;
    command.validate().map_err(|error| {
        docstring_error(format!("invalid plan: {}: {}", error.code, error.message))
    })?;
    Ok(params)
}

/// Spec 031 R4: plan variables named `secret_<NAME>` are filled from the runner secrets.
pub const SECRET_VARIABLE_PREFIX: &str = "secret_";

fn collect_placeholders(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            let mut rest = text.as_str();
            while let Some(start) = rest.find("${") {
                let after = &rest[start + 2..];
                let Some(end) = after.find('}') else { break };
                out.push(after[..end].to_string());
                rest = &after[end + 1..];
            }
        }
        Value::Array(items) => items
            .iter()
            .for_each(|item| collect_placeholders(item, out)),
        Value::Object(map) => map
            .values()
            .for_each(|item| collect_placeholders(item, out)),
        _ => {}
    }
}

/// Spec 031 R4: `(variable, secret name)` of every `${secret_NAME}` placeholder in the plan,
/// sorted and without duplicates. The secret name is canonical (`api_token` -> `API_TOKEN`).
pub fn plan_secret_refs(params: &Map<String, Value>) -> Vec<(String, String)> {
    let mut names = Vec::new();
    for (key, value) in params {
        if key != "variables" {
            collect_placeholders(value, &mut names);
        }
    }
    let mut refs: Vec<(String, String)> = names
        .into_iter()
        .filter_map(|variable| {
            let lower = variable.to_ascii_lowercase();
            lower.starts_with(SECRET_VARIABLE_PREFIX).then(|| {
                let secret = canonical_secret_name(&variable[SECRET_VARIABLE_PREFIX.len()..]);
                (variable, secret)
            })
        })
        .collect();
    refs.sort();
    refs.dedup();
    refs
}

/// Spec 031 R4: the plan with `variables.secret_<NAME>` set from `resolve(NAME)`. The steps
/// keep their placeholders: the daemon interpolates them and redacts sensitive variables.
pub fn inject_plan_secrets(
    params: &Map<String, Value>,
    resolve: impl Fn(&str) -> Result<String, CommandError>,
) -> Result<Map<String, Value>, CommandError> {
    let refs = plan_secret_refs(params);
    let mut params = params.clone();
    if refs.is_empty() {
        return Ok(params);
    }
    let variables = params
        .entry("variables")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(variables) = variables else {
        return Err(docstring_error("plan variables must be an object"));
    };
    for (variable, secret) in refs {
        variables.insert(variable, Value::String(resolve(&secret)?));
    }
    Ok(params)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(table: &[&[&str]]) -> Vec<Vec<String>> {
        table
            .iter()
            .map(|row| row.iter().map(|cell| cell.to_string()).collect())
            .collect()
    }

    #[test]
    fn s025_docstring_media_type_and_dedent() {
        assert_eq!(
            split_docstring("\nhola\n  mundo\n"),
            ("hola\n  mundo".to_string(), None)
        );
        assert_eq!(
            split_docstring("json\n      {\"steps\": []}\n"),
            ("{\"steps\": []}".to_string(), Some("json".to_string()))
        );
        assert_eq!(
            split_docstring("\n    a\n\n    b\n"),
            ("a\n\nb".to_string(), None)
        );
    }

    #[test]
    fn s025_form_table_with_value_and_secret_headers() {
        let plain = form_rows(&rows(&[&["Email", "a@b.test"], &["Name", "Ana"]])).unwrap();
        assert_eq!(plain.len(), 2);
        assert_eq!(plain[0].value, FormValue::Text("a@b.test".into()));
        let headed = form_rows(&rows(&[&["campo", "valor"], &["Email", "x"]])).unwrap();
        assert_eq!(headed.len(), 1);
        assert_eq!(headed[0].field, "Email");
        let secret = form_rows(&rows(&[&["field", "secret"], &["Password", "pass-word"]])).unwrap();
        assert_eq!(secret[0].value, FormValue::Secret("PASS_WORD".into()));
        let es = form_rows(&rows(&[&["Campo", "Secreto"], &["Clave", "CLAVE"]])).unwrap();
        assert_eq!(es[0].value, FormValue::Secret("CLAVE".into()));
        for (bad, why) in [
            (rows(&[&["field", "value"]]), "header only"),
            (rows(&[&["a", "b", "c"]]), "three columns"),
            (rows(&[&["", "b"]]), "empty field"),
            (rows(&[&["field", "secret"], &["P", "--"]]), "bad secret"),
        ] {
            assert_eq!(
                form_rows(&bad).unwrap_err().code,
                "INVALID_STEP_TABLE",
                "{why}"
            );
        }
        let many: Vec<Vec<String>> = (0..65).map(|i| vec![format!("f{i}"), "v".into()]).collect();
        assert_eq!(form_rows(&many).unwrap_err().code, "INVALID_STEP_TABLE");
    }

    #[test]
    fn s025_rows_table_needs_text_in_every_row() {
        assert_eq!(
            expected_rows(&rows(&[&["Ana", " 42 "], &["Luis", ""]])).unwrap(),
            vec![vec!["Ana".to_string(), "42".into()], vec!["Luis".into()]]
        );
        assert_eq!(
            expected_rows(&rows(&[&["", " "]])).unwrap_err().code,
            "INVALID_STEP_TABLE"
        );
    }

    #[test]
    fn s025_r6_plan_docstring_is_validated_by_plan_contract() {
        let params = plan_params(
            r#"{"steps":[{"op":"click","ref":"${r}"}],"variables":{"r":"r1"},"stopOnError":true}"#,
            Some("json"),
        )
        .unwrap();
        assert!(params.contains_key("steps") && !params.contains_key("space"));
        let steps: Vec<Value> = (0..65)
            .map(|_| json!({"op": "press", "key": "Tab"}))
            .collect();
        let too_many = json!({"steps": steps}).to_string();
        assert_eq!(
            plan_params(&too_many, None).unwrap_err().code,
            "INVALID_STEP_DOCSTRING"
        );
        for (bad, media) in [
            (r#"{"steps":[{"op":"teleport"}]}"#, None),
            (r#"{"steps":[]}"#, Some("yaml")),
            (
                r#"{"space":"s","steps":[{"op":"press","key":"Tab"}]}"#,
                None,
            ),
            ("not json", None),
            ("[1]", None),
        ] {
            assert_eq!(
                plan_params(bad, media).unwrap_err().code,
                "INVALID_STEP_DOCSTRING",
                "{bad}"
            );
        }
    }

    #[test]
    fn s031_r4_plan_secret_placeholders_are_named_validated_and_injected() {
        let content = r#"{"steps":[
            {"op":"navigate","url":"https://x.test/?u=${user}"},
            {"op":"fill","ref":"r1","text":"${secret_PASSWORD}"},
            {"op":"fill","ref":"r2","text":"${secret_api_token}-${secret_PASSWORD}"}
          ],"variables":{"user":"ana"}}"#;
        let params = plan_params(content, Some("json")).expect("placeholders validate");
        assert_eq!(
            plan_secret_refs(&params),
            [
                ("secret_PASSWORD".to_string(), "PASSWORD".to_string()),
                ("secret_api_token".to_string(), "API_TOKEN".to_string()),
            ]
        );
        let injected = inject_plan_secrets(&params, |name| match name {
            "PASSWORD" => Ok("s3cr3t".to_string()),
            "API_TOKEN" => Ok("t0k3n".to_string()),
            other => panic!("unexpected secret {other}"),
        })
        .unwrap();
        assert_eq!(
            injected["variables"],
            json!({"user": "ana", "secret_PASSWORD": "s3cr3t", "secret_api_token": "t0k3n"})
        );
        assert_eq!(
            injected["steps"], params["steps"],
            "steps keep the placeholders"
        );
        // Without variables the object is created; a missing secret fails the step.
        let bare =
            plan_params(r#"{"steps":[{"op":"type","text":"${secret_PIN}"}]}"#, None).unwrap();
        assert_eq!(
            inject_plan_secrets(&bare, |_| Ok("1234".into())).unwrap()["variables"],
            json!({"secret_PIN": "1234"})
        );
        let missing = inject_plan_secrets(&bare, |name| {
            Err(CommandError::new(
                "SECRET_NOT_FOUND",
                format!("secret {name} is not configured"),
            ))
        })
        .unwrap_err();
        assert_eq!(missing.code, "SECRET_NOT_FOUND");
        assert!(
            plan_secret_refs(
                &plan_params(r#"{"steps":[{"op":"press","key":"Tab"}]}"#, None).unwrap()
            )
            .is_empty()
        );
    }

    #[test]
    fn s031_r4_plan_must_not_set_secret_variables_itself() {
        for bad in [
            r#"{"steps":[{"op":"type","text":"${secret_X}"}],"variables":{"secret_X":"inline"}}"#,
            r#"{"steps":[{"op":"press","key":"Tab"}],"variables":{"Secret_y":"inline"}}"#,
            r#"{"steps":[{"op":"type","text":"${secret_}"}]}"#,
        ] {
            let error = plan_params(bad, None).unwrap_err();
            assert_eq!(error.code, "INVALID_STEP_DOCSTRING", "{bad}");
            assert!(error.message.contains("secret"), "{}", error.message);
        }
    }
}
