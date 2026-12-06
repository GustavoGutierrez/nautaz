//! Spec 025: the only place that knows how a Cucumber Expression becomes a matcher.
//!
//! Backed by the `cucumber-expressions` crate (feature `into-regex`). Swapping it for a
//! hand-written matcher means rewriting this module only: the registry sees
//! [`compile`] and [`Compiled::captures`].

use regex::Regex;

/// A compiled, anchored (`^…$`) expression.
#[derive(Debug, Clone)]
pub struct Compiled {
    regex: Regex,
    params: Vec<String>,
}

/// One parameter value: the matched text (for `{string}`, without its quotes) and its
/// character offset in the step text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    pub value: String,
    pub start: usize,
    /// `{string}` only: the value was single-quoted.
    pub single_quoted: bool,
}

/// Parameter type names of an expression, in order (`{string}`, `{role}`, …).
pub fn parameter_names(expression: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut chars = expression.chars();
    while let Some(character) = chars.next() {
        match character {
            '\\' => {
                chars.next();
            }
            '{' => names.push(chars.by_ref().take_while(|c| *c != '}').collect()),
            _ => {}
        }
    }
    names
}

/// Compile `expression` with the built-in parameter types plus `custom` (name, regex).
/// Custom regexes must not contain capturing groups (use `(?:…)`).
pub fn compile(expression: &str, custom: &[(&str, &str)]) -> Result<Compiled, String> {
    let parameters: std::collections::HashMap<&str, &str> = custom.iter().copied().collect();
    let regex = cucumber_expressions::Expression::regex_with_parameters(expression, &parameters)
        .map_err(|error| format!("invalid expression {expression:?}: {error}"))?;
    Ok(Compiled {
        regex,
        params: parameter_names(expression),
    })
}

impl Compiled {
    pub fn regex(&self) -> &str {
        self.regex.as_str()
    }

    /// The parameter values when the whole text matches, in parameter order.
    pub fn captures(&self, text: &str) -> Option<Vec<Capture>> {
        let found = self.regex.captures(text)?;
        // Groups appear in parameter order. A single-group parameter is one unnamed
        // group; a multi-group one (`{string}`) is named `__<id>_<n>` and only one of its
        // alternatives participates.
        let mut values: Vec<Capture> = Vec::new();
        let mut last_id: Option<String> = None;
        for (index, name) in self.regex.capture_names().enumerate().skip(1) {
            let id = name.and_then(|name| {
                let rest = name.strip_prefix("__")?;
                let (id, _) = rest.split_once('_')?;
                Some(id.to_string())
            });
            let continues = id.is_some() && id == last_id;
            if !continues {
                values.push(Capture {
                    value: String::new(),
                    start: 0,
                    single_quoted: false,
                });
            }
            last_id = id;
            if let Some(group) = found.get(index) {
                let slot = values.last_mut().expect("slot pushed");
                slot.value = group.as_str().to_string();
                slot.start = text[..group.start()].chars().count();
                slot.single_quoted = name.is_some_and(|name| name.ends_with("_1"));
            }
        }
        if values.len() != self.params.len() {
            return None;
        }
        Some(values)
    }

    pub fn params(&self) -> &[String] {
        &self.params
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUSTOM: [(&str, &str); 2] = [("role", "[a-z]+"), ("key", "\"[^\"]+\"|[A-Za-z0-9+]+")];

    #[test]
    fn s025_expr_compiles_anchored_and_extracts_typed_groups_in_order() {
        let compiled = compile("I click the {role} {string}", &CUSTOM).unwrap();
        assert!(compiled.regex().starts_with('^') && compiled.regex().ends_with('$'));
        let values = compiled.captures("I click the button \"Sign in\"").unwrap();
        assert_eq!(
            values
                .iter()
                .map(|value| value.value.as_str())
                .collect::<Vec<_>>(),
            ["button", "Sign in"]
        );
        assert_eq!(
            values[1].start, 20,
            "offset of the value, inside the quotes"
        );
        assert!(!values[1].single_quoted);
        let single = compiled.captures("I click the link 'Ayuda'").unwrap();
        assert_eq!(single[1].value, "Ayuda");
        assert!(single[1].single_quoted);
        assert!(
            compiled
                .captures("I click the button \"Sign in\" now")
                .is_none()
        );
        assert!(compiled.captures("x I click the button \"a\"").is_none());

        let two = compile("I fill {string} with {string}", &CUSTOM).unwrap();
        let values = two.captures("I fill \"Email\" with \"\"").unwrap();
        assert_eq!(values[0].value, "Email");
        assert_eq!(values[1].value, "");
        let numbers = compile("a clean space of {int} by {int}", &CUSTOM).unwrap();
        let values = numbers.captures("a clean space of 800 by 600").unwrap();
        assert_eq!(
            (values[0].value.as_str(), values[1].value.as_str()),
            ("800", "600")
        );
        assert_eq!(numbers.params(), ["int", "int"]);
        let key = compile("I press {key}", &CUSTOM).unwrap();
        assert_eq!(key.captures("I press Ctrl+A").unwrap()[0].value, "Ctrl+A");
        assert_eq!(
            key.captures("I press \"Enter\"").unwrap()[0].value,
            "\"Enter\""
        );
        assert!(key.captures("I press the Enter key").is_none());
    }

    #[test]
    fn s025_expr_rejects_unknown_parameter_types_and_bad_syntax() {
        assert!(compile("I see {colour}", &CUSTOM).is_err());
        assert!(compile("I see {string", &CUSTOM).is_err());
        assert_eq!(
            parameter_names("the {role} {string} is {state}"),
            ["role", "string", "state"]
        );
        assert_eq!(parameter_names("a \\{literal} {int}"), ["int"]);
    }
}
