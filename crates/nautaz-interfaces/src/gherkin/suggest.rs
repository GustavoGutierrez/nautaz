//! Spec 025 D7: deterministic suggestions for an unknown step. Edit distance between the
//! step (quoted values and integers replaced by `{string}`/`{int}`) and each expression;
//! ties broken by id, language and expression. Never executed, never an LLM.
//! Spec 031 R5: the template fills every parameter with a value of the step text that
//! converts with the parameter's type; otherwise the slot stays `{type}`.

use super::expr::Capture;
use super::params;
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

/// Spec 031 R5: values of an unknown step that convert with each parameter type, in text
/// order. Quoted values are `{string}` only; the rest come from the unquoted words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Candidates {
    /// Re-quoted with `"` (inner `"` escaped), ready for a template.
    pub strings: Vec<String>,
    pub ints: Vec<String>,
    pub floats: Vec<String>,
    pub roles: Vec<String>,
    pub states: Vec<String>,
    pub durations: Vec<String>,
    /// Key chords with an upper-case first letter or a `+` (`Enter`, `Ctrl+A`): a bare
    /// lower-case word like `up` or `end` is ordinary text.
    pub keys: Vec<String>,
    /// Upper-case names (`PASSWORD`, `API_TOKEN`).
    pub secrets: Vec<String>,
}

/// The words of `text` outside quotes, trimmed of surrounding punctuation.
fn unquoted_words(text: &str) -> Vec<String> {
    let mut outside = String::new();
    let mut chars = text.chars();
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
            outside.push(' ');
        } else {
            outside.push(character);
        }
    }
    outside
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '.' | '!' | '?')))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn converts(kind: &str, raw: &str) -> bool {
    params::convert(
        kind,
        &Capture {
            value: raw.to_string(),
            start: 0,
            single_quoted: false,
        },
    )
    .is_ok()
}

impl Candidates {
    pub fn from_text(text: &str) -> Self {
        let mut found = Self {
            strings: quoted_values(text)
                .iter()
                .map(|value| format!("\"{}\"", value.replace('"', "\\\"")))
                .collect(),
            ..Self::default()
        };
        let words = unquoted_words(text);
        for (index, word) in words.iter().enumerate() {
            if word.parse::<i64>().is_ok() {
                found.ints.push(word.clone());
                if let Some(unit) = words.get(index + 1)
                    && converts("duration", &format!("{word} {unit}"))
                {
                    found.durations.push(format!("{word} {unit}"));
                }
            } else if word.contains('.') && word.parse::<f64>().is_ok_and(f64::is_finite) {
                found.floats.push(word.clone());
            } else if word.starts_with(|c: char| c.is_ascii_digit()) && converts("duration", word) {
                found.durations.push(word.clone());
            }
            if word.chars().all(|c| c.is_ascii_lowercase()) && converts("role", word) {
                found.roles.push(word.clone());
            }
            if converts("state", word) {
                found.states.push(word.clone());
            }
            let chord_like =
                word.contains('+') || word.starts_with(|c: char| c.is_ascii_uppercase());
            if word.chars().count() > 1 && chord_like && converts("key", word) {
                found.keys.push(word.clone());
            }
            let upper_name = word.starts_with(|c: char| c.is_ascii_uppercase())
                && word
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            if word.chars().count() > 1 && upper_name {
                found.secrets.push(word.clone());
            }
        }
        found
    }

    fn values(&self, kind: &str) -> &[String] {
        match kind {
            "string" => &self.strings,
            "int" => &self.ints,
            "float" => &self.floats,
            "role" => &self.roles,
            "state" => &self.states,
            "duration" => &self.durations,
            "key" => &self.keys,
            "secret" => &self.secrets,
            _ => &[],
        }
    }
}

/// The expression with each `{type}` replaced by the next unused candidate of that type.
fn template(expression: &str, candidates: &Candidates) -> String {
    let mut used: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut out = String::new();
    let mut chars = expression.chars();
    while let Some(character) = chars.next() {
        match character {
            '\\' => {
                out.push(character);
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '{' => {
                let kind: String = chars.by_ref().take_while(|c| *c != '}').collect();
                let index = used.entry(kind.clone()).or_insert(0);
                match candidates.values(&kind).get(*index) {
                    Some(value) => out.push_str(value),
                    None => out.push_str(&format!("{{{kind}}}")),
                }
                *index += 1;
            }
            _ => out.push(character),
        }
    }
    out
}

/// The `limit` closest definitions to `text`.
pub fn suggest(text: &str, defs: &[StepDef], limit: usize) -> Vec<Suggestion> {
    let wanted = shape(text);
    let values = Candidates::from_text(text);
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
        // Spec 031 R5: `{role}` is filled from the step text when a known role is there.
        assert_eq!(first[0].template, "I click the button \"Entrar\"");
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

    #[test]
    fn s031_r5_templates_fill_typed_parameters_from_the_step_text() {
        let defs = definitions();
        let top = |text: &str| suggest(text, &defs, 1).remove(0);
        let click = top("I clik the link 'Ayuda'");
        assert_eq!(click.id, "click.role");
        assert_eq!(click.template, "I click the link \"Ayuda\"");
        // An unknown role word is not a role: the slot stays literal.
        assert_eq!(
            top("I clik the buton \"Entrar\"").template,
            "I click the {role} \"Entrar\""
        );
        let state = top("el checkbox \"Términos\" esta marcado");
        assert_eq!(state.id, "expect.state");
        assert_eq!(state.template, "el checkbox \"Términos\" está marcado");
        let count = top("I see 3 element with role button");
        assert_eq!(count.id, "expect.count");
        assert_eq!(count.template, "I see 3 elements with role button");
        let wait = top("I wiat 250 ms");
        assert_eq!(wait.id, "wait");
        assert_eq!(wait.template, "I wait 250 ms");
        // `2 minutos` is not a duration: `{duration}` stays.
        assert_eq!(top("espero 2 minutos").template, "espero {duration}");
        let key = top("I pres Ctrl+A");
        assert_eq!(key.id, "press");
        assert_eq!(key.template, "I press Ctrl+A");
        let secret = top("I fil \"Password\" with secret PASSWORD");
        assert_eq!(secret.id, "fill.secret");
        assert_eq!(secret.template, "I fill \"Password\" with secret PASSWORD");
        let space = top("a clean space of 800 x 600");
        assert_eq!(space.template, "a clean space of 800 by 600");
        assert_eq!(
            suggest("I clik the link 'Ayuda'", &defs, 3),
            suggest("I clik the link 'Ayuda'", &defs, 3),
            "deterministic"
        );
    }

    #[test]
    fn s031_r5_candidates_only_keep_values_that_convert() {
        let found = Candidates::from_text(
            "pulso el boton 'Ir' con Enter y hidden 12 en 30 s y la clave TOKEN_2",
        );
        assert_eq!(found.strings, ["\"Ir\""]);
        assert_eq!(found.ints, ["12", "30"]);
        assert_eq!(found.durations, ["30 s"]);
        assert_eq!(found.states, ["hidden"]);
        assert_eq!(found.keys, ["Enter"]);
        assert_eq!(found.secrets, ["TOKEN_2"]);
        assert!(found.roles.is_empty(), "boton is not a role");
    }
}
