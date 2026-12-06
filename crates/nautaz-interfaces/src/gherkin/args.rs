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
    let mut checked = params.clone();
    checked.insert("space".into(), json!("gherkin"));
    let command: Command = serde_json::from_value(json!({"method": "plan", "params": checked}))
        .map_err(|error| docstring_error(format!("invalid plan: {error}")))?;
    command.validate().map_err(|error| {
        docstring_error(format!("invalid plan: {}: {}", error.code, error.message))
    })?;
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
}
