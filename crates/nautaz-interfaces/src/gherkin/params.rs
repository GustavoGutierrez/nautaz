//! Spec 025 D2: typed step parameters. Each custom type has a regex (no capturing groups)
//! for the matcher and a conversion that validates the value before anything runs.

use super::expr::Capture;
use nautaz_protocol::{AX_INTERACTIVE_ROLES, CommandError, ElementState, KeyChord};
use serde_json::{Value, json};

/// Longest `I wait` accepted (ms).
pub const MAX_WAIT_MS: u64 = 60_000;

/// Spec 031 R3: default and bounds of `--step-timeout` (ms).
pub const DEFAULT_STEP_TIMEOUT_MS: u64 = 5_000;
pub const MIN_STEP_TIMEOUT_MS: u64 = 1_000;
pub const MAX_STEP_TIMEOUT_MS: u64 = 60_000;

/// Spec 031 R3: `--step-timeout MS`, an integer in `1000..=60000`.
pub fn parse_step_timeout(raw: &str) -> Result<u64, CommandError> {
    raw.trim()
        .parse::<u64>()
        .ok()
        .filter(|ms| (MIN_STEP_TIMEOUT_MS..=MAX_STEP_TIMEOUT_MS).contains(ms))
        .ok_or_else(|| {
            CommandError::invalid_argument(format!(
                "--step-timeout must be an integer of milliseconds in \
                 {MIN_STEP_TIMEOUT_MS}..={MAX_STEP_TIMEOUT_MS}, got {raw:?}"
            ))
        })
}

/// Non-interactive roles also accepted by `{role}` (headings, tables, landmarks…).
pub const STRUCTURAL_ROLES: [&str; 24] = [
    "heading",
    "img",
    "row",
    "cell",
    "columnheader",
    "rowheader",
    "table",
    "grid",
    "gridcell",
    "list",
    "listitem",
    "dialog",
    "alertdialog",
    "alert",
    "status",
    "navigation",
    "main",
    "region",
    "form",
    "article",
    "banner",
    "contentinfo",
    "paragraph",
    "group",
];

/// ES/EN words of `{state}` and the spec 023 state they mean.
pub const STATE_WORDS: [(&str, ElementState); 16] = [
    ("visible", ElementState::Visible),
    ("hidden", ElementState::Hidden),
    ("oculto", ElementState::Hidden),
    ("enabled", ElementState::Enabled),
    ("habilitado", ElementState::Enabled),
    ("disabled", ElementState::Disabled),
    ("deshabilitado", ElementState::Disabled),
    ("checked", ElementState::Checked),
    ("marcado", ElementState::Checked),
    ("unchecked", ElementState::Unchecked),
    ("desmarcado", ElementState::Unchecked),
    ("focused", ElementState::Focused),
    ("enfocado", ElementState::Focused),
    ("editable", ElementState::Editable),
    ("habilitada", ElementState::Enabled),
    ("deshabilitada", ElementState::Disabled),
];

/// One parameter type: name, matcher regex (`None` = built-in) and an example value per
/// language (the overlap corpus instantiates every expression with them).
#[derive(Debug, Clone, Copy)]
pub struct ParamType {
    pub name: &'static str,
    pub regex: Option<&'static str>,
    pub description: &'static str,
    pub example_en: &'static str,
    pub example_es: &'static str,
}

pub const PARAM_TYPES: [ParamType; 9] = [
    ParamType {
        name: "string",
        regex: None,
        description: "double- or single-quoted text; \\\" and \\' escape a quote",
        example_en: "\"Sample\"",
        example_es: "\"Ejemplo\"",
    },
    ParamType {
        name: "int",
        regex: None,
        description: "integer",
        example_en: "3",
        example_es: "3",
    },
    ParamType {
        name: "float",
        regex: None,
        description: "number",
        example_en: "1.5",
        example_es: "1.5",
    },
    ParamType {
        name: "word",
        regex: None,
        description: "one word without spaces",
        example_en: "word",
        example_es: "palabra",
    },
    ParamType {
        name: "role",
        regex: Some("[a-z]+"),
        description: "ARIA role: interactive roles (button, link, textbox, checkbox, …) or structural ones (heading, row, dialog, …)",
        example_en: "link",
        example_es: "link",
    },
    ParamType {
        name: "key",
        regex: Some("\"[^\"]+\"|[A-Za-z0-9+]+"),
        description: "key chord, bare or quoted: Enter, Tab, Ctrl+A, F12, \"Shift+Tab\"",
        example_en: "Enter",
        example_es: "Enter",
    },
    ParamType {
        name: "secret",
        regex: Some("\"[^\"]+\"|'[^']+'|[A-Za-z0-9_]+"),
        description: "secret name, bare or quoted; upper-cased, non-alphanumerics become _",
        example_en: "PASSWORD",
        example_es: "PASSWORD",
    },
    ParamType {
        name: "duration",
        regex: Some("\\d+ ?[A-Za-z]+"),
        description: "N ms or N s (0..=60000 ms)",
        example_en: "200 ms",
        example_es: "2 s",
    },
    ParamType {
        name: "state",
        regex: Some("[A-Za-zÁÉÍÓÚáéíóúÑñ]+"),
        description: "visible|hidden|enabled|disabled|checked|unchecked|focused|editable (ES: visible|oculto|habilitado|deshabilitado|marcado|desmarcado|enfocado|editable)",
        example_en: "checked",
        example_es: "marcado",
    },
];

/// `(name, regex)` of the custom types, as the matcher wants them.
pub fn custom_regexes() -> Vec<(&'static str, &'static str)> {
    PARAM_TYPES
        .iter()
        .filter_map(|param| param.regex.map(|regex| (param.name, regex)))
        .collect()
}

pub fn param_type(name: &str) -> Option<&'static ParamType> {
    PARAM_TYPES.iter().find(|param| param.name == name)
}

/// Every role `{role}` accepts.
pub fn known_roles() -> impl Iterator<Item = &'static str> {
    AX_INTERACTIVE_ROLES
        .iter()
        .chain(STRUCTURAL_ROLES.iter())
        .copied()
}

/// A converted, validated parameter value.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Text(String),
    Int(i64),
    Float(f64),
    Word(String),
    Role(String),
    Key(String),
    /// Canonical secret name (the value is resolved only when the step runs).
    Secret(String),
    DurationMs(u64),
    State(ElementState),
}

impl Arg {
    /// Dry-run / report view. Secrets show their name only.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Text(text) => json!({"type": "string", "value": text}),
            Self::Int(value) => json!({"type": "int", "value": value}),
            Self::Float(value) => json!({"type": "float", "value": value}),
            Self::Word(value) => json!({"type": "word", "value": value}),
            Self::Role(role) => json!({"type": "role", "value": role}),
            Self::Key(key) => json!({"type": "key", "value": key}),
            Self::Secret(name) => json!({"type": "secret", "name": name}),
            Self::DurationMs(ms) => json!({"type": "duration", "ms": ms}),
            Self::State(state) => json!({"type": "state", "value": state.as_str()}),
        }
    }
}

fn invalid(message: String) -> CommandError {
    CommandError::new("INVALID_STEP_PARAMETER", message)
}

fn unquote(raw: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = raw
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner;
        }
    }
    raw
}

/// Upper-case, non-alphanumerics to `_` (same rule as `--secret NAME=VALUE`).
pub fn canonical_secret_name(name: &str) -> String {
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

/// Convert one captured value of parameter type `name`.
pub fn convert(name: &str, capture: &Capture) -> Result<Arg, CommandError> {
    let raw = capture.value.as_str();
    match name {
        "string" => Ok(Arg::Text(if capture.single_quoted {
            raw.replace("\\'", "'")
        } else {
            raw.replace("\\\"", "\"")
        })),
        "int" => raw
            .parse::<i64>()
            .map(Arg::Int)
            .map_err(|_| invalid(format!("{raw:?} is not an integer"))),
        "float" => raw
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(Arg::Float)
            .ok_or_else(|| invalid(format!("{raw:?} is not a finite number"))),
        "word" => Ok(Arg::Word(raw.to_string())),
        "role" => {
            if known_roles().any(|role| role == raw) {
                Ok(Arg::Role(raw.to_string()))
            } else {
                Err(invalid(format!(
                    "unknown role {raw:?}; use one of: {}",
                    known_roles().collect::<Vec<_>>().join(", ")
                )))
            }
        }
        "key" => {
            let key = unquote(raw);
            KeyChord::parse(key)
                .map(|_| Arg::Key(key.to_string()))
                .map_err(|error| invalid(format!("invalid key {key:?}: {}", error.message)))
        }
        "secret" => {
            let name = canonical_secret_name(unquote(raw));
            if name.trim_matches('_').is_empty() {
                Err(invalid(format!("invalid secret name {raw:?}")))
            } else {
                Ok(Arg::Secret(name))
            }
        }
        "duration" => {
            let digits: String = raw.chars().take_while(char::is_ascii_digit).collect();
            let unit = raw[digits.len()..].trim();
            let value: u64 = digits
                .parse()
                .map_err(|_| invalid(format!("invalid duration {raw:?}")))?;
            let ms = match unit {
                "ms" => Some(value),
                "s" => value.checked_mul(1_000),
                _ => {
                    return Err(invalid(format!(
                        "duration unit must be ms or s, got {unit:?}"
                    )));
                }
            };
            match ms {
                Some(ms) if ms <= MAX_WAIT_MS => Ok(Arg::DurationMs(ms)),
                _ => Err(invalid(format!(
                    "duration {raw:?} exceeds {MAX_WAIT_MS} ms"
                ))),
            }
        }
        "state" => {
            let word = raw.to_lowercase();
            STATE_WORDS
                .iter()
                .find(|(candidate, _)| *candidate == word)
                .map(|(_, state)| Arg::State(*state))
                .ok_or_else(|| invalid(format!("unknown state {raw:?}")))
        }
        other => Err(invalid(format!("unknown parameter type {other:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(raw: &str) -> Capture {
        Capture {
            value: raw.to_string(),
            start: 0,
            single_quoted: false,
        }
    }

    #[test]
    fn s031_r3_step_timeout_accepts_1000_to_60000_ms() {
        assert_eq!(DEFAULT_STEP_TIMEOUT_MS, 5_000);
        for (raw, ms) in [
            ("1000", 1_000),
            ("7500", 7_500),
            ("60000", 60_000),
            (" 9000 ", 9_000),
        ] {
            assert_eq!(parse_step_timeout(raw).unwrap(), ms, "{raw}");
        }
        for raw in [
            "999",
            "60001",
            "0",
            "-5",
            "5s",
            "",
            "1e4",
            "99999999999999999999",
        ] {
            let error = parse_step_timeout(raw).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{raw}");
            assert!(error.message.contains("1000..=60000"), "{}", error.message);
        }
    }

    #[test]
    fn s025_r3_role_param_rejects_unknown_roles() {
        assert_eq!(
            convert("role", &value("button")).unwrap(),
            Arg::Role("button".into())
        );
        assert_eq!(
            convert("role", &value("heading")).unwrap(),
            Arg::Role("heading".into())
        );
        let error = convert("role", &value("buton")).unwrap_err();
        assert_eq!(error.code, "INVALID_STEP_PARAMETER");
        assert!(error.message.contains("unknown role"), "{}", error.message);
    }

    #[test]
    fn s025_r3_key_param_uses_key_chord_parse() {
        assert_eq!(
            convert("key", &value("Enter")).unwrap(),
            Arg::Key("Enter".into())
        );
        assert_eq!(
            convert("key", &value("\"Ctrl+A\"")).unwrap(),
            Arg::Key("Ctrl+A".into())
        );
        assert_eq!(
            convert("key", &value("Entr")).unwrap_err().code,
            "INVALID_STEP_PARAMETER"
        );
    }

    #[test]
    fn s025_r3_duration_accepts_ms_and_s_bounded() {
        for (raw, ms) in [("200 ms", 200), ("200ms", 200), ("2 s", 2_000), ("0 ms", 0)] {
            assert_eq!(
                convert("duration", &value(raw)).unwrap(),
                Arg::DurationMs(ms),
                "{raw}"
            );
        }
        assert_eq!(
            convert("duration", &value("60 s")).unwrap(),
            Arg::DurationMs(60_000)
        );
        for raw in ["61 s", "60001 ms", "2 h", "99999999999999999999 s"] {
            assert_eq!(
                convert("duration", &value(raw)).unwrap_err().code,
                "INVALID_STEP_PARAMETER",
                "{raw}"
            );
        }
    }

    #[test]
    fn s025_r3_secret_param_canonicalizes_like_secret_store() {
        assert_eq!(
            convert("secret", &value("password")).unwrap(),
            Arg::Secret("PASSWORD".into())
        );
        assert_eq!(
            convert("secret", &value("\"api-token 2\"")).unwrap(),
            Arg::Secret("API_TOKEN_2".into())
        );
        assert_eq!(
            convert("secret", &value("'x1'")).unwrap(),
            Arg::Secret("X1".into())
        );
        assert_eq!(
            convert("secret", &value("\"--\"")).unwrap_err().code,
            "INVALID_STEP_PARAMETER"
        );
    }

    #[test]
    fn s025_state_param_maps_es_en_words() {
        for (word, state) in [
            ("visible", ElementState::Visible),
            ("oculto", ElementState::Hidden),
            ("hidden", ElementState::Hidden),
            ("Marcado", ElementState::Checked),
            ("desmarcado", ElementState::Unchecked),
            ("habilitado", ElementState::Enabled),
            ("disabled", ElementState::Disabled),
            ("enfocado", ElementState::Focused),
            ("editable", ElementState::Editable),
        ] {
            assert_eq!(
                convert("state", &value(word)).unwrap(),
                Arg::State(state),
                "{word}"
            );
        }
        assert_eq!(
            convert("state", &value("roto")).unwrap_err().code,
            "INVALID_STEP_PARAMETER"
        );
    }

    #[test]
    fn s025_string_param_unescapes_its_own_quote() {
        assert_eq!(
            convert("string", &value("say \\\"hi\\\"")).unwrap(),
            Arg::Text("say \"hi\"".into())
        );
        let single = Capture {
            value: "it\\'s".into(),
            start: 0,
            single_quoted: true,
        };
        assert_eq!(
            convert("string", &single).unwrap(),
            Arg::Text("it's".into())
        );
    }
}
