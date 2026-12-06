//! Spec 025 D7: deterministic suggestions for an unknown step. Edit distance between the
//! step (quoted values and integers replaced by `{string}`/`{int}`) and each expression;
//! ties broken by id, language and expression. Never executed, never an LLM.

use super::steps::StepDef;
use serde_json::{Value, json};

pub const MAX_SUGGESTIONS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub id: &'static str,
    pub lang: &'static str,
    pub expression: &'static str,
    /// The expression with the step's quoted values in its `{string}` slots.
    pub template: String,
    pub distance: usize,
}

impl Suggestion {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "lang": self.lang,
            "expression": self.expression,
            "template": self.template,
            "distance": self.distance,
        })
    }
}

/// Quoted values (`"…"` or `'…'`) of a step text, in order.
pub fn quoted_values(text: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '"' && character != '\'' {
            continue;
        }
        let mut value = String::new();
        let mut closed = false;
        while let Some(next) = chars.next() {
            if next == '\\' {
                if let Some(escaped) = chars.next() {
                    value.push(escaped);
                }
                continue;
            }
            if next == character {
                closed = true;
                break;
            }
            value.push(next);
        }
        if closed {
            values.push(value);
        }
    }
    values
}

/// The comparison form of a step: quoted values -> `{string}`, integers -> `{int}`,
/// lower-case, whitespace collapsed.
pub fn shape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.trim().chars().peekable();
    while let Some(character) = chars.next() {
        if character == '"' || character == '\'' {
            let mut escaped = false;
            for next in chars.by_ref() {
                if escaped {
                    escaped = false;
                } else if next == '\\' {
                    escaped = true;
                } else if next == character {
                    break;
                }
            }
            out.push_str("{string}");
        } else if character.is_ascii_digit() {
            while chars.peek().is_some_and(char::is_ascii_digit) {
                chars.next();
            }
            out.push_str("{int}");
        } else {
            out.extend(character.to_lowercase());
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Levenshtein distance over characters.
pub fn distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (row, left_char) in left.chars().enumerate() {
        let mut current = vec![row + 1; right.len() + 1];
        for (column, right_char) in right.iter().enumerate() {
            let cost = usize::from(left_char != *right_char);
            current[column + 1] = (previous[column] + cost)
                .min(previous[column + 1] + 1)
                .min(current[column] + 1);
        }
        previous = current;
    }
    previous[right.len()]
}

fn template(expression: &str, values: &[String]) -> String {
    let mut out = String::new();
    let mut rest = expression;
    let mut values = values.iter();
    while let Some(start) = rest.find("{string}") {
        out.push_str(&rest[..start]);
        match values.next() {
            Some(value) => out.push_str(&format!("\"{}\"", value.replace('"', "\\\""))),
            None => out.push_str("{string}"),
        }
        rest = &rest[start + "{string}".len()..];
    }
    out.push_str(rest);
    out
}

/// The `limit` closest definitions to `text`.
pub fn suggest(text: &str, defs: &[StepDef], limit: usize) -> Vec<Suggestion> {
    let wanted = shape(text);
    let values = quoted_values(text);
    let mut ranked: Vec<Suggestion> = defs
        .iter()
        .map(|def| Suggestion {
            id: def.id,
            lang: def.lang.as_str(),
            expression: def.expression,
            template: template(def.expression, &values),
            distance: distance(&wanted, &def.expression.to_lowercase()),
        })
        .collect();
    ranked.sort_by(|a, b| {
        (a.distance, a.id, a.lang, a.expression).cmp(&(b.distance, b.id, b.lang, b.expression))
    });
    ranked.truncate(limit);
    ranked
}

#[cfg(test)]
mod tests {
    use super::super::steps::definitions;
    use super::*;

    #[test]
    fn s025_r10_suggestions_top3_deterministic() {
        let defs = definitions();
        let first = suggest("I clik the button \"Entrar\"", &defs, MAX_SUGGESTIONS);
        assert_eq!(first.len(), 3);
        assert_eq!(first[0].id, "click.role");
        assert_eq!(first[0].template, "I click the {role} \"Entrar\"");
        assert!(
            first
                .windows(2)
                .all(|pair| pair[0].distance <= pair[1].distance)
        );
        assert_eq!(
            first,
            suggest("I clik the button \"Entrar\"", &defs, 3),
            "deterministic"
        );
        let spanish = suggest("completo campo \"Email\" con \"a@b\"", &defs, 3);
        assert_eq!(spanish[0].id, "fill");
        assert_eq!(spanish[0].lang, "es");
        assert_eq!(
            spanish[0].template,
            "completo el campo \"Email\" con \"a@b\""
        );
        let waits = suggest("espero 2 minutos", &defs, 3);
        assert_eq!(waits[0].id, "wait");
    }

    #[test]
    fn s025_r10_ties_break_by_id_then_lang() {
        let defs = definitions();
        let ranked = suggest("zzzz", &defs, defs.len());
        for pair in ranked.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            assert!(
                (a.distance, a.id, a.lang, a.expression)
                    <= (b.distance, b.id, b.lang, b.expression)
            );
        }
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(shape("  I see 'a b'  and 42 "), "i see {string} and {int}");
        assert_eq!(quoted_values("x \"a \\\" b\" 'c'"), ["a \" b", "c"]);
    }
}
