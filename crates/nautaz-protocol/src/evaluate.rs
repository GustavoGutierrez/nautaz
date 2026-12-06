//! Spec 027 (D3): restricted `evaluate` — run a caller's JavaScript in an isolated world of
//! a space's page.
//!
//! Denied by default behind two keys: the process must start with `--allow-evaluate` (or
//! `NAUTAZ_ALLOW_EVALUATE=1`, a user decision the agent cannot take over the socket) **and**
//! the space must have `policy.evaluate:"allow"`. Pure model only: the access decision,
//! query validation and limits, the expression actually run and the bounded, redacted
//! result. Redaction never stops a script from sending data out by itself: the safety is
//! the access rule, not the output filter.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_EVALUATE_SOURCE_BYTES: usize = 16 * 1024;
pub const MAX_EVALUATE_ARG_BYTES: usize = 16 * 1024;
pub const DEFAULT_EVALUATE_RESULT_BYTES: u64 = 16 * 1024;
pub const MAX_EVALUATE_RESULT_BYTES: u64 = 256 * 1024;
pub const DEFAULT_EVALUATE_TIMEOUT_MS: u64 = 2_000;
pub const MAX_EVALUATE_TIMEOUT_MS: u64 = 10_000;
/// Name of the isolated world (`Page.createIsolatedWorld`).
pub const EVALUATE_WORLD: &str = "nautaz-evaluate";
/// Process switch (serve, stdin service and window) and its environment variable.
pub const ALLOW_EVALUATE_FLAG: &str = "--allow-evaluate";
pub const ENV_ALLOW_EVALUATE: &str = "NAUTAZ_ALLOW_EVALUATE";
/// Spec 033 (R4): the third key of `world:"main"` (process switch and its variable).
pub const ALLOW_EVALUATE_MAIN_WORLD_FLAG: &str = "--allow-evaluate-main-world";
pub const ENV_ALLOW_EVALUATE_MAIN_WORLD: &str = "NAUTAZ_ALLOW_EVALUATE_MAIN_WORLD";
/// Longest exception message returned (first line only, no stack).
pub const MAX_EVALUATE_MESSAGE_CHARS: usize = 512;

/// `policy.evaluate`: `deny` (default) | `allow` (isolated world) | `main` (spec 033:
/// also the page's main world; needs both process switches).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EvaluatePolicy {
    #[default]
    Deny,
    Allow,
    Main,
}
impl EvaluatePolicy {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value {
            "deny" => Ok(Self::Deny),
            "allow" => Ok(Self::Allow),
            "main" => Ok(Self::Main),
            other => Err(CommandError::invalid_argument(format!(
                "evaluate must be deny, allow or main, got {other:?}"
            ))),
        }
    }
}

/// Spec 033 (R4): where the code runs. `isolated` (default) shares the DOM but not the
/// page's globals; `main` is the page's own world (can call the app's functions, and the
/// page can see and alter the code and its result).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EvaluateWorld {
    #[default]
    Isolated,
    Main,
}
impl EvaluateWorld {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Isolated => "isolated",
            Self::Main => "main",
        }
    }
}

/// The process switches of `evaluate`, set only on the user's command line or
/// environment: `--allow-evaluate` and (spec 033) `--allow-evaluate-main-world`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EvaluateSwitches {
    pub evaluate: bool,
    pub main_world: bool,
}

/// `policy.state`: `allow` (default, lease-gated) | `deny`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StatePolicy {
    #[default]
    Allow,
    Deny,
}
impl StatePolicy {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value {
            "deny" => Ok(Self::Deny),
            "allow" => Ok(Self::Allow),
            other => Err(CommandError::invalid_argument(format!(
                "state must be deny or allow, got {other:?}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvaluateQuery {
    #[serde(default)]
    pub space: String,
    /// A JavaScript expression (awaited when it is a promise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    /// A function declaration called with `arg` (awaited when it returns a promise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    /// JSON argument of `function`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg: Option<Value>,
    /// F24 frame (`f0` = main document, the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    /// Spec 033 (R4): `isolated` (default) or `main` (third key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<EvaluateWorld>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_result_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
    /// Plan steps only: store the JSON result in a variable.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}
impl EvaluateQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.space.is_empty() || self.space.len() > 128 {
            return Err(CommandError::invalid_argument(
                "evaluate requires a space (1-128 characters)",
            ));
        }
        let code = match (&self.expression, &self.function) {
            (Some(code), None) | (None, Some(code)) => code,
            _ => {
                return Err(CommandError::invalid_argument(
                    "evaluate takes exactly one of expression or function",
                ));
            }
        };
        if code.trim().is_empty() || code.len() > MAX_EVALUATE_SOURCE_BYTES {
            return Err(CommandError::invalid_argument(format!(
                "the evaluated code must be 1..={MAX_EVALUATE_SOURCE_BYTES} bytes"
            )));
        }
        if let Some(arg) = &self.arg {
            if self.function.is_none() {
                return Err(CommandError::invalid_argument(
                    "arg is only valid with function",
                ));
            }
            let bytes = serde_json::to_vec(arg)
                .map(|b| b.len())
                .unwrap_or(usize::MAX);
            if bytes > MAX_EVALUATE_ARG_BYTES {
                return Err(CommandError::invalid_argument(format!(
                    "arg is {bytes} bytes as JSON; at most {MAX_EVALUATE_ARG_BYTES}"
                )));
            }
        }
        if self
            .timeout_ms
            .is_some_and(|ms| !(1..=MAX_EVALUATE_TIMEOUT_MS).contains(&ms))
        {
            return Err(CommandError::invalid_argument(format!(
                "timeoutMs must be 1..={MAX_EVALUATE_TIMEOUT_MS}"
            )));
        }
        if self
            .max_result_bytes
            .is_some_and(|bytes| !(1..=MAX_EVALUATE_RESULT_BYTES).contains(&bytes))
        {
            return Err(CommandError::invalid_argument(format!(
                "maxResultBytes must be 1..={MAX_EVALUATE_RESULT_BYTES}"
            )));
        }
        if self.world() == EvaluateWorld::Main && self.frame_number()? != 0 {
            return Err(CommandError::invalid_argument(
                "world main reaches the main document only (frame f0)",
            ));
        }
        self.frame_number()?;
        if let Some(name) = &self.as_var {
            validate_variable_name(name)?;
        }
        Ok(())
    }
    /// The expression run in the isolated world: `expression`, or `function` called with
    /// `arg` as a JSON literal (line breaks keep a trailing `//` comment out of the call).
    pub fn source(&self) -> String {
        match (&self.expression, &self.function) {
            (Some(expression), _) => expression.clone(),
            (None, Some(function)) => {
                let arg = self
                    .arg
                    .as_ref()
                    .map(|arg| serde_json::to_string(arg).unwrap_or_else(|_| "null".into()))
                    .unwrap_or_default();
                format!("(\n{function}\n)({arg})")
            }
            (None, None) => String::new(),
        }
    }
    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms.unwrap_or(DEFAULT_EVALUATE_TIMEOUT_MS)
    }
    pub fn world(&self) -> EvaluateWorld {
        self.world.unwrap_or_default()
    }
    pub fn max_result_bytes(&self) -> u64 {
        self.max_result_bytes
            .unwrap_or(DEFAULT_EVALUATE_RESULT_BYTES)
    }
    /// The F24 frame number (`f0` when absent).
    pub fn frame_number(&self) -> Result<u32, CommandError> {
        match self.frame.as_deref() {
            None => Ok(0),
            Some(frame) => frame
                .strip_prefix('f')
                .filter(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
                .and_then(|digits| digits.parse().ok())
                .ok_or_else(|| {
                    CommandError::invalid_argument(format!(
                        "frame must be an F24 frame id such as f0 (main document), got {frame:?}"
                    ))
                }),
        }
    }
}

/// Whether the process was started with the evaluate switch (`--allow-evaluate` or
/// `NAUTAZ_ALLOW_EVALUATE=1|true`).
pub fn process_allows_evaluate(flag: bool, env: Option<&str>) -> bool {
    flag || matches!(env.map(str::trim), Some("1" | "true"))
}

/// The double key: process switch first (`EVALUATE_DISABLED`), then the space policy
/// (`POLICY_DENY`).
pub fn evaluate_allowed(process_enabled: bool, policy: EvaluatePolicy) -> Result<(), CommandError> {
    if !process_enabled {
        return Err(evaluate_disabled());
    }
    match policy {
        EvaluatePolicy::Allow | EvaluatePolicy::Main => Ok(()),
        EvaluatePolicy::Deny => Err(CommandError::new(
            "POLICY_DENY",
            "evaluate is denied in this space; the user can allow it with `nautaz cli policy` \
             ({\"evaluate\":\"allow\"}); never through MCP",
        )),
    }
}

fn evaluate_disabled() -> CommandError {
    CommandError::new(
        "EVALUATE_DISABLED",
        format!(
            "evaluate is disabled in this process: only the user can start Nautaz with \
             {ALLOW_EVALUATE_FLAG} (or {ENV_ALLOW_EVALUATE}=1); an agent must not enable it on its own"
        ),
    )
}

fn main_world_disabled() -> CommandError {
    CommandError::new(
        "EVALUATE_DISABLED",
        format!(
            "world main is disabled in this process: only the user can start Nautaz with \
             {ALLOW_EVALUATE_FLAG} and {ALLOW_EVALUATE_MAIN_WORLD_FLAG} (or \
             {ENV_ALLOW_EVALUATE_MAIN_WORLD}=1); an agent must not enable it on its own"
        ),
    )
    .with_details(json!({"world": "main"}))
}

/// Spec 033 (R4): the decision for one call. The isolated world keeps the double key of
/// spec 027 (`policy.evaluate` `allow` or `main`); the main world needs three keys: both
/// process switches and `policy.evaluate:"main"`.
pub fn evaluate_world_allowed(
    switches: EvaluateSwitches,
    policy: EvaluatePolicy,
    world: EvaluateWorld,
) -> Result<(), CommandError> {
    evaluate_allowed(switches.evaluate, policy)?;
    if world == EvaluateWorld::Isolated {
        return Ok(());
    }
    if !switches.main_world {
        return Err(main_world_disabled());
    }
    if policy != EvaluatePolicy::Main {
        return Err(CommandError::new(
            "POLICY_DENY",
            "world main is denied in this space; the user can allow it with `nautaz cli policy` \
             ({\"evaluate\":\"main\"}); never through MCP",
        )
        .with_details(json!({"world": "main"})));
    }
    Ok(())
}

/// `policy.evaluate` may be set to `allow` only in a process started with the switch, and
/// to `main` (spec 033) only with both switches; `deny` is always accepted.
pub fn evaluate_policy_change(
    switches: EvaluateSwitches,
    requested: &str,
) -> Result<EvaluatePolicy, CommandError> {
    let policy = EvaluatePolicy::parse(requested)?;
    if policy != EvaluatePolicy::Deny && !switches.evaluate {
        return Err(evaluate_disabled());
    }
    if policy == EvaluatePolicy::Main && !switches.main_world {
        return Err(main_world_disabled());
    }
    Ok(policy)
}

fn redact_result(value: &mut Value, secrets: &SecretValues) {
    match value {
        Value::String(text) => {
            if looks_like_jwt(text) {
                *text = REDACTED.to_string();
                return;
            }
            if !secrets.is_empty() {
                *text = secrets.scrub(text);
            }
            let trimmed = text.trim();
            if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
                && !trimmed.contains(char::is_whitespace)
            {
                *text = redact_display_url(trimmed);
            }
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| redact_result(item, secrets)),
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if storage_key_is_sensitive(key) && !child.is_null() {
                    *child = json!(REDACTED);
                } else {
                    redact_result(child, secrets);
                }
            }
        }
        _ => {}
    }
}

/// Redact (tracked secrets, sensitive object keys, JWT-shaped strings, URL query secrets)
/// and bound the result: `EVALUATE_RESULT_TOO_LARGE` above `max_bytes` (measured after
/// redaction). Returns the value and its JSON size.
pub fn bound_evaluate_result(
    value: Value,
    max_bytes: u64,
    secrets: &SecretValues,
) -> Result<(Value, usize), CommandError> {
    let mut value = value;
    redact_result(&mut value, secrets);
    let bytes = serde_json::to_vec(&value)
        .map(|b| b.len())
        .unwrap_or(usize::MAX);
    if bytes as u64 > max_bytes {
        return Err(CommandError::new(
            "EVALUATE_RESULT_TOO_LARGE",
            format!("the result is {bytes} bytes as JSON; maxResultBytes is {max_bytes}"),
        )
        .with_details(json!({"bytes": bytes, "maxResultBytes": max_bytes})));
    }
    Ok((value, bytes))
}

/// `EVALUATE_EXCEPTION` with the first line of the message only (no stack), bounded and
/// scrubbed.
pub fn evaluate_exception(description: &str, secrets: &SecretValues) -> CommandError {
    let first = description.lines().next().unwrap_or_default().trim();
    let mut message: String = first.chars().take(MAX_EVALUATE_MESSAGE_CHARS).collect();
    if first.chars().count() > MAX_EVALUATE_MESSAGE_CHARS {
        message.push('…');
    }
    if !secrets.is_empty() {
        message = secrets.scrub(&message);
    }
    if message.is_empty() {
        message = "the evaluated code threw".into();
    }
    CommandError::new("EVALUATE_EXCEPTION", message)
}

/// `EVALUATE_TIMEOUT`: the script was stopped; it may have changed the page.
pub fn evaluate_timeout(timeout_ms: u64) -> CommandError {
    CommandError::new(
        "EVALUATE_TIMEOUT",
        format!("the evaluated code did not finish within {timeout_ms} ms and was stopped"),
    )
    .with_details(json!({"timeoutMs": timeout_ms, "effectsMayHaveApplied": true}))
}

/// `capabilities.evaluate` (spec 027 shape; the main world off).
pub fn evaluate_capability(process_enabled: bool) -> Value {
    evaluate_capability_with(EvaluateSwitches {
        evaluate: process_enabled,
        main_world: false,
    })
}

/// `capabilities.evaluate` with both process switches (spec 033: `worlds`, `mainWorld`).
pub fn evaluate_capability_with(switches: EvaluateSwitches) -> Value {
    json!({
        "enabled": switches.evaluate,
        "world": "isolated",
        "worlds": ["isolated", "main"],
        "mainWorld": {
            "enabled": switches.evaluate && switches.main_world,
            "flag": ALLOW_EVALUATE_MAIN_WORLD_FLAG,
            "env": ENV_ALLOW_EVALUATE_MAIN_WORLD,
            "policy": "main",
            "frames": "main-document",
            "pageCanObserve": true,
        },
        "policy": {"default": "deny", "values": ["deny", "allow", "main"], "mcp": false},
        "processSwitch": {"flag": ALLOW_EVALUATE_FLAG, "env": ENV_ALLOW_EVALUATE},
        "maxSourceBytes": MAX_EVALUATE_SOURCE_BYTES,
        "maxArgBytes": MAX_EVALUATE_ARG_BYTES,
        "defaultMaxResultBytes": DEFAULT_EVALUATE_RESULT_BYTES,
        "maxResultBytes": MAX_EVALUATE_RESULT_BYTES,
        "defaultTimeoutMs": DEFAULT_EVALUATE_TIMEOUT_MS,
        "maxTimeoutMs": MAX_EVALUATE_TIMEOUT_MS,
        "frames": "main-and-same-process",
        "plan": "allowEvaluate",
        "act": false,
        "untrusted": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(value: Value) -> Result<EvaluateQuery, CommandError> {
        let query: EvaluateQuery = serde_json::from_value(value)
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        query.validate()?;
        Ok(query)
    }

    #[test]
    fn s027_r9_evaluate_double_key_decision() {
        // Deny by default: no switch, no policy.
        assert_eq!(EvaluatePolicy::default(), EvaluatePolicy::Deny);
        let code =
            |r: Result<(), CommandError>| r.map(|_| "OK".to_string()).unwrap_or_else(|e| e.code);
        assert_eq!(
            code(evaluate_allowed(false, EvaluatePolicy::Deny)),
            "EVALUATE_DISABLED"
        );
        assert_eq!(
            code(evaluate_allowed(false, EvaluatePolicy::Allow)),
            "EVALUATE_DISABLED"
        );
        assert_eq!(
            code(evaluate_allowed(true, EvaluatePolicy::Deny)),
            "POLICY_DENY"
        );
        assert_eq!(code(evaluate_allowed(true, EvaluatePolicy::Allow)), "OK");
        // The policy cannot be opened without the process switch.
        let off = EvaluateSwitches::default();
        let on = EvaluateSwitches {
            evaluate: true,
            main_world: false,
        };
        assert_eq!(
            evaluate_policy_change(off, "allow").unwrap_err().code,
            "EVALUATE_DISABLED"
        );
        assert_eq!(
            evaluate_policy_change(off, "deny").unwrap(),
            EvaluatePolicy::Deny
        );
        assert_eq!(
            evaluate_policy_change(on, "allow").unwrap(),
            EvaluatePolicy::Allow
        );
        assert_eq!(
            evaluate_policy_change(on, "yes").unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        // The switch: flag or env 1/true only.
        assert!(!process_allows_evaluate(false, None));
        assert!(process_allows_evaluate(true, None));
        assert!(process_allows_evaluate(false, Some("1")));
        assert!(process_allows_evaluate(false, Some("true")));
        for off in ["0", "", "false", "no", "yes"] {
            assert!(!process_allows_evaluate(false, Some(off)), "{off}");
        }
        assert_eq!(StatePolicy::default(), StatePolicy::Allow);
        assert!(StatePolicy::parse("maybe").is_err());
        assert_eq!(evaluate_capability(false)["enabled"], false);
        assert_eq!(evaluate_capability(true)["policy"]["mcp"], false);
    }

    #[test]
    fn s033_r4_main_world_needs_a_third_key() {
        // The query: isolated by default, main only when named.
        let isolated = query(json!({"space":"s","expression":"1"})).unwrap();
        assert_eq!(isolated.world(), EvaluateWorld::Isolated);
        let main =
            query(json!({"space":"s","expression":"window.app.version","world":"main"})).unwrap();
        assert_eq!(main.world(), EvaluateWorld::Main);
        assert_eq!(main.world().as_str(), "main");
        assert!(query(json!({"space":"s","expression":"1","world":"isolated"})).is_ok());
        assert!(query(json!({"space":"s","expression":"1","world":"page"})).is_err());
        // Main world reaches the main document only.
        assert!(query(json!({"space":"s","expression":"1","world":"main","frame":"f1"})).is_err());
        assert!(query(json!({"space":"s","expression":"1","world":"main","frame":"f0"})).is_ok());
        // policy.evaluate gains "main" (which also allows the isolated world).
        assert_eq!(EvaluatePolicy::parse("main").unwrap(), EvaluatePolicy::Main);
        let code =
            |r: Result<(), CommandError>| r.map(|_| "OK".to_string()).unwrap_or_else(|e| e.code);
        let both = EvaluateSwitches {
            evaluate: true,
            main_world: true,
        };
        let only_evaluate = EvaluateSwitches {
            evaluate: true,
            main_world: false,
        };
        let only_main = EvaluateSwitches {
            evaluate: false,
            main_world: true,
        };
        use EvaluatePolicy::{Allow, Deny, Main};
        use EvaluateWorld::{Isolated, Main as MainWorld};
        // Isolated: unchanged double key; main policy allows it too.
        assert_eq!(
            code(evaluate_world_allowed(only_evaluate, Allow, Isolated)),
            "OK"
        );
        assert_eq!(code(evaluate_world_allowed(both, Main, Isolated)), "OK");
        assert_eq!(
            code(evaluate_world_allowed(only_evaluate, Deny, Isolated)),
            "POLICY_DENY"
        );
        assert_eq!(
            code(evaluate_world_allowed(only_main, Main, Isolated)),
            "EVALUATE_DISABLED"
        );
        // Main: the process switch of evaluate, the main-world switch and policy main.
        assert_eq!(code(evaluate_world_allowed(both, Main, MainWorld)), "OK");
        assert_eq!(
            code(evaluate_world_allowed(only_main, Main, MainWorld)),
            "EVALUATE_DISABLED"
        );
        let missing = evaluate_world_allowed(only_evaluate, Main, MainWorld).unwrap_err();
        assert_eq!(missing.code, "EVALUATE_DISABLED");
        assert!(
            missing.message.contains(ALLOW_EVALUATE_MAIN_WORLD_FLAG),
            "{}",
            missing.message
        );
        let policy = evaluate_world_allowed(both, Allow, MainWorld).unwrap_err();
        assert_eq!(policy.code, "POLICY_DENY");
        assert!(policy.message.contains("\"main\""), "{}", policy.message);
        assert_eq!(
            code(evaluate_world_allowed(both, Deny, MainWorld)),
            "POLICY_DENY"
        );
        // The policy can only be set to main with both switches.
        assert_eq!(
            evaluate_policy_change(only_evaluate, "main")
                .unwrap_err()
                .code,
            "EVALUATE_DISABLED"
        );
        assert_eq!(
            evaluate_policy_change(only_main, "main").unwrap_err().code,
            "EVALUATE_DISABLED"
        );
        assert_eq!(evaluate_policy_change(both, "main").unwrap(), Main);
        assert_eq!(
            evaluate_policy_change(only_evaluate, "allow").unwrap(),
            Allow
        );
        // The main-world switch: flag or env 1/true only.
        assert!(!process_allows_evaluate(false, Some("yes")));
        assert!(process_allows_evaluate(false, Some("1")));
        assert_eq!(
            ENV_ALLOW_EVALUATE_MAIN_WORLD,
            "NAUTAZ_ALLOW_EVALUATE_MAIN_WORLD"
        );
        // Capabilities announce the worlds and the switch.
        let capability = evaluate_capability_with(both);
        assert_eq!(capability["worlds"], json!(["isolated", "main"]));
        assert_eq!(capability["mainWorld"]["enabled"], true);
        assert_eq!(
            capability["mainWorld"]["flag"],
            ALLOW_EVALUATE_MAIN_WORLD_FLAG
        );
        assert_eq!(
            evaluate_capability_with(only_evaluate)["mainWorld"]["enabled"],
            false
        );
        assert_eq!(evaluate_capability(true)["world"], "isolated");
    }

    #[test]
    fn s027_r11_evaluate_limits() {
        let ok = query(json!({"space":"s","function":"(sel) => document.querySelectorAll(sel).length","arg":"h1"})).unwrap();
        assert_eq!(ok.timeout_ms(), DEFAULT_EVALUATE_TIMEOUT_MS);
        assert_eq!(ok.max_result_bytes(), DEFAULT_EVALUATE_RESULT_BYTES);
        assert_eq!(ok.frame_number().unwrap(), 0);
        let source = ok.source();
        assert!(source.contains("document.querySelectorAll(sel).length"));
        assert!(source.trim_end().ends_with("(\"h1\")"), "{source}");
        // A trailing line comment cannot swallow the call.
        let commented = query(json!({"space":"s","function":"() => 1 // done"})).unwrap();
        assert!(
            commented.source().contains("// done\n"),
            "{}",
            commented.source()
        );
        assert!(commented.source().trim_end().ends_with("()"));
        let expression = query(
            json!({"space":"s","expression":"document.title","frame":"f2",
            "timeoutMs":10000,"maxResultBytes":262144}),
        )
        .unwrap();
        assert_eq!(expression.source(), "document.title");
        assert_eq!(expression.frame_number().unwrap(), 2);
        for bad in [
            json!({"space":"s"}),
            json!({"space":"","expression":"1"}),
            json!({"space":"s","expression":"1","function":"() => 1"}),
            json!({"space":"s","expression":""}),
            json!({"space":"s","expression":"   "}),
            json!({"space":"s","expression":"1","arg":2}),
            json!({"space":"s","expression":"x".repeat(MAX_EVALUATE_SOURCE_BYTES + 1)}),
            json!({"space":"s","function":"(a) => a","arg":"y".repeat(MAX_EVALUATE_ARG_BYTES)}),
            json!({"space":"s","expression":"1","timeoutMs":0}),
            json!({"space":"s","expression":"1","timeoutMs":10001}),
            json!({"space":"s","expression":"1","maxResultBytes":0}),
            json!({"space":"s","expression":"1","maxResultBytes":262145}),
            json!({"space":"s","expression":"1","frame":"main"}),
            json!({"space":"s","expression":"1","frame":"f-1"}),
            json!({"space":"s","expression":"1","world":"top"}),
        ] {
            assert!(query(bad.clone()).is_err(), "{bad}");
        }
        // Result size after redaction.
        let none = SecretValues::default();
        let (value, bytes) = bound_evaluate_result(json!(["32px", "24px"]), 1024, &none).unwrap();
        assert_eq!(value, json!(["32px", "24px"]));
        assert_eq!(bytes, 15);
        let error = bound_evaluate_result(json!("z".repeat(100)), 50, &none).unwrap_err();
        assert_eq!(error.code, "EVALUATE_RESULT_TOO_LARGE");
        assert_eq!(error.details.as_ref().unwrap()["maxResultBytes"], 50);
        assert_eq!(error.details.as_ref().unwrap()["bytes"], 102);
        // Timeouts may have applied effects; exceptions keep the first line only.
        let timeout = evaluate_timeout(2000);
        assert_eq!(timeout.code, "EVALUATE_TIMEOUT");
        assert_eq!(timeout.details.unwrap()["effectsMayHaveApplied"], true);
        let exception = evaluate_exception(
            "Error: boom\n    at <anonymous>:1:7\n    at f (x.js:2:3)",
            &none,
        );
        assert_eq!(exception.code, "EVALUATE_EXCEPTION");
        assert_eq!(exception.message, "Error: boom");
        let long = evaluate_exception(&"e".repeat(2000), &none);
        assert!(long.message.chars().count() <= MAX_EVALUATE_MESSAGE_CHARS + 1);
    }

    #[test]
    fn s027_r12_evaluate_result_is_redacted() {
        let mut secrets = SecretValues::default();
        secrets.remember("hunter2-secret");
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl";
        let raw = json!({
            "note": "the password is hunter2-secret",
            "auth_token": "plain-token-value",
            "nested": [{"session": "abc-session"}, "https://app.example.test/cb?token=t0k&q=ok", jwt],
            "fontSize": "32px",
        });
        let (value, bytes) = bound_evaluate_result(raw, 4096, &secrets).unwrap();
        let text = value.to_string();
        assert_eq!(bytes, text.len());
        for leaked in [
            "hunter2-secret",
            "plain-token-value",
            "abc-session",
            "t0k",
            jwt,
        ] {
            assert!(!text.contains(leaked), "{leaked} in {text}");
        }
        assert_eq!(value["note"], "the password is [redacted]");
        assert_eq!(value["auth_token"], REDACTED);
        assert_eq!(value["nested"][0]["session"], REDACTED);
        assert!(value["nested"][1].as_str().unwrap().contains("q=ok"));
        assert_eq!(value["nested"][2], REDACTED);
        assert_eq!(value["fontSize"], "32px");
        // Exception messages are scrubbed too.
        let exception = evaluate_exception("Error: leaked hunter2-secret", &secrets);
        assert!(!exception.message.contains("hunter2-secret"));
    }
}

#[cfg(test)]
mod command_tests {
    use super::*;

    fn command(value: Value) -> Result<Command, CommandError> {
        let command: Command = serde_json::from_value(value)
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        command.validate()?;
        Ok(command)
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s027_r13_plan_rejects_evaluate_without_allow_evaluate() {
        let step = json!({"op":"evaluate","function":"(s) => document.querySelectorAll(s).length","arg":"h1","as":"count"});
        let plan = |extra: Value| {
            let mut params =
                json!({"space":"s","steps":[{"op":"navigate","url":"https://example.test"}, step]});
            if let Value::Object(extra) = extra {
                params.as_object_mut().unwrap().extend(extra);
            }
            command(json!({"method":"plan","params":params}))
        };
        let error = plan(json!({})).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(error.message.contains("allowEvaluate"), "{}", error.message);
        assert!(plan(json!({"allowEvaluate": false})).is_err());
        let ok = plan(json!({"allowEvaluate": true})).unwrap();
        let Command::Plan {
            steps,
            allow_evaluate,
            ..
        } = &ok
        else {
            panic!()
        };
        assert!(*allow_evaluate);
        // The step runs with the plan's space and lease; the code is never interpolated.
        let mut variables = std::collections::BTreeMap::new();
        variables.insert("x".to_string(), "1".to_string());
        let templated = PlanStep::Evaluate(Box::new(EvaluateQuery {
            expression: Some("`${x}`".into()),
            ..serde_json::from_value(json!({"expression":"1"})).unwrap()
        }));
        let Command::Evaluate(query) = templated
            .interpolate(&variables)
            .unwrap()
            .to_command("s", Some("L"), 5_000)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(query.expression.as_deref(), Some("`${x}`"));
        assert_eq!(query.lease.as_deref(), Some("L"));
        assert_eq!(steps[1].op_name(), "evaluate");
        assert!(plan_step_has_effects(&steps[1]));
        // A step cannot carry its own space/lease.
        assert!(
            command(
                json!({"method":"plan","params":{"space":"s","allowEvaluate":true,
            "steps":[{"op":"evaluate","expression":"1","lease":"L"}]}})
            )
            .is_err()
        );
        // act never takes evaluate; evaluate outside a plan takes no `as`.
        assert!(command(json!({"method":"act","params":{"space":"s","action":{"kind":"evaluate","expression":"1"}}})).is_err());
        assert!(
            command(json!({"method":"evaluate","params":{"space":"s","expression":"1","as":"x"}}))
                .is_err()
        );
        // Commands: evaluate and state are lease-gated, storage only for writes.
        let evaluate =
            command(json!({"method":"evaluate","params":{"space":"s","expression":"1"}})).unwrap();
        assert!(evaluate.requires_lease());
        let read =
            command(json!({"method":"storage","params":{"space":"s","action":"list"}})).unwrap();
        assert!(!read.requires_lease());
        let write = command(
            json!({"method":"storage","params":{"space":"s","action":"clear","lease":"L"}}),
        )
        .unwrap();
        assert!(write.requires_lease());
        assert_eq!(write.lease_token(), Some("L"));
        let state = command(
            json!({"method":"state","params":{"space":"s","action":"load",
            "path":"/tmp/x.json","domains":["example.test"]}}),
        )
        .unwrap();
        assert!(state.requires_lease());
        // policy.evaluate/state parse; evaluate alone is a valid patch.
        assert!(
            command(json!({"method":"policy","params":{"space":"s","evaluate":"allow"}})).is_ok()
        );
        assert!(command(json!({"method":"policy","params":{"space":"s","state":"deny"}})).is_ok());
        assert!(
            command(json!({"method":"policy","params":{"space":"s","evaluate":"maybe"}})).is_err()
        );
        let policies = serde_json::to_value(PagePolicies::default()).unwrap();
        assert_eq!(policies["evaluate"], "deny");
        assert_eq!(policies["state"], "allow");
    }

    #[test]
    fn s033_evidence_records_the_world_and_the_encryption_and_plans_keep_the_keys() {
        // evaluate: the world of the run; state: whether the file is encrypted (never keys).
        let data = evidence_result_data(
            "evaluate",
            &json!({"result":1,"bytes":1,"sha256":"aa","world":"main"}),
        )
        .unwrap();
        assert_eq!(data["world"], "main");
        let data = evidence_result_data(
            "state",
            &json!({"path":"/s/t.json","cookies":1,"bytes":9,"sha256":"bb","encrypted":true,
                "keyId":"k-1","key":"SECRET-KEY"}),
        )
        .unwrap();
        assert_eq!(data["encrypted"], true);
        assert_eq!(data["keyId"], "k-1");
        assert!(!data.to_string().contains("SECRET-KEY"));
        // The world travels in the args and in a plan step (the engine checks the keys at
        // run time, so a plan never widens them).
        let args = redact_evidence_args(
            "evaluate",
            &json!({"space":"s","expression":"1","world":"main"}),
        );
        assert_eq!(args["world"], "main");
        let plan = command(
            json!({"method":"plan","params":{"space":"s","allowEvaluate":true,
            "steps":[{"op":"evaluate","expression":"window.app.v","world":"main"}]}}),
        )
        .unwrap();
        let Command::Plan { steps, .. } = plan else {
            panic!()
        };
        let Command::Evaluate(query) = steps[0]
            .interpolate(&Default::default())
            .unwrap()
            .to_command("s", None, 1_000)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(query.world(), EvaluateWorld::Main);
        // policy main parses as a policy patch.
        assert!(
            command(json!({"method":"policy","params":{"space":"s","evaluate":"main"}})).is_ok()
        );
    }

    #[test]
    fn s027_evidence_records_evaluate_without_result_and_state_without_contents() {
        let mut recorder = EvidenceRecorder::new(
            "e".into(),
            "s".into(),
            EvidenceConfig::new(false, None, None, None),
            0,
            0,
        );
        // evaluate: code kept (bounded), arg redacted, always effects.
        let params =
            json!({"space":"s","function":"(t) => t.length","arg":"secret-arg-value","lease":"L"});
        let seq = recorder
            .record_command("evaluate", &params, Ok(()), 3, Some(1), 1, 1)
            .unwrap();
        let result = json!({"result":{"answer":"RESULT-VALUE"},"bytes":24,"sha256":"ab12","world":"isolated","durationMs":3});
        recorder.record_data(seq, evidence_result_data("evaluate", &result).unwrap());
        let entry = recorder.entries().last().unwrap().clone();
        assert_eq!(entry.effects, Some(true));
        let args = entry.args.clone().unwrap();
        assert_eq!(args["function"], "(t) => t.length");
        assert_eq!(args["arg"], REDACTED);
        assert_eq!(
            entry.data,
            Some(json!({"resultBytes":24,"resultSha256":"ab12","world":"isolated"}))
        );
        // Long code is cut to fit, never dropped wholesale.
        let long = json!({"space":"s","expression":"x".repeat(MAX_EVALUATE_SOURCE_BYTES)});
        let args = redact_evidence_args("evaluate", &long);
        assert_eq!(args["codeTruncated"], true);
        assert!(args["expression"].as_str().unwrap().len() < MAX_EVIDENCE_ARGS_BYTES);
        // storage set: keys and sizes only.
        let set =
            json!({"space":"s","action":"set","items":{"auth_token":"tok-123456","theme":"dark"}});
        let args = redact_evidence_args("storage", &set);
        assert!(!args.to_string().contains("tok-123456") && !args.to_string().contains("dark"));
        assert_eq!(args["items"]["theme"]["bytes"], 4);
        assert!(evidence_command_has_effects("storage", &set));
        assert!(!evidence_command_has_effects(
            "storage",
            &json!({"action":"get"})
        ));
        // state: op, path, counts and sha256; never the file contents.
        let state = json!({"path":"/home/me/.auth/tienda.json","cookies":3,"origins":1,
            "localStorageItems":2,"bytes":512,"sha256":"cd34","cookieSession":"id-1",
            "warnings":[{"code":"DEVICE_BOUND_SKIPPED"}],"skipped":{"cookies":{"domain":1}},
            "stateFile":{"cookies":[{"value":"FILE-SECRET"}]}});
        let data = evidence_result_data("state", &state).unwrap();
        assert!(!data.to_string().contains("FILE-SECRET"));
        assert_eq!(data["sha256"], "cd34");
        assert_eq!(data["cookies"], 3);
        assert_eq!(data["localStorageItems"], 2);
        assert!(evidence_command_has_effects(
            "state",
            &json!({"action":"load"})
        ));
        assert!(!evidence_command_has_effects(
            "state",
            &json!({"action":"save"})
        ));
        assert!(evidence_result_data("click", &json!({})).is_none());
        let seq = recorder
            .record_command(
                "state",
                &json!({"space":"s","action":"save","path":"/x.json","domains":["a.test"]}),
                Ok(()),
                1,
                None,
                2,
                2,
            )
            .unwrap();
        recorder.record_data(seq, data);
        recorder.record_command("storage", &set, Ok(()), 1, None, 3, 3);
        // Re-execution: evaluate marked requiresEvaluate (the plan still needs the user's
        // allowEvaluate), state and storage never replayed.
        let doc = recorder.timeline_document();
        let text = doc.to_string();
        assert!(!text.contains("RESULT-VALUE") && !text.contains("secret-arg-value"));
        let reexecution = &doc["reexecution"];
        let steps = reexecution["plan"]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0]["op"], "evaluate");
        assert!(steps[0].get("arg").is_none());
        assert!(reexecution["plan"].get("allowEvaluate").is_none());
        assert_eq!(reexecution["annotations"][0]["requiresEvaluate"], true);
        let skipped: Vec<&str> = reexecution["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["op"].as_str().unwrap())
            .collect();
        assert_eq!(skipped, vec!["state", "storage"]);
    }
}
