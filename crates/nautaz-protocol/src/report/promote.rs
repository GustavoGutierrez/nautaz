//! Spec 044-B (E03): promote recorded evidence to a repeatable case.
//!
//! From an evidence timeline (`nautaz.evidence/v1`, already redacted) this builds a
//! locale-neutral case (`nautaz.case/v1`): the steps up to a chosen step or finding, each
//! mapped to one Gherkin step of the runner's vocabulary (spec 025) and to typed `plan`
//! steps. [`case_feature`] writes the `.feature` text in English or Spanish.
//!
//! Rules: a case is never run by building it (replay and execution are distinct actions);
//! typed text is never in the evidence, so every typed value becomes a secret
//! (`secret NAME` in Gherkin, `${secret_NAME}` in the plan); a redacted value is never
//! written as a literal; locators prefer the recorded `locator`, then the element the
//! command reached (role + accessible name), and coordinates or a CSS selector alone are
//! not a Gherkin locator; a step the vocabulary cannot say is kept as a commented
//! `# UNSUPPORTED` line and listed, never dropped.

use super::super::*;

use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

pub const CASE_SCHEMA: &str = "nautaz.case/v1";

/// What to promote. Without `until_seq`/`finding` the case ends at the first failed
/// command (or the last command when nothing failed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromoteOptions {
    pub until_seq: Option<u64>,
    pub finding: Option<String>,
    pub name: Option<String>,
    /// Origin the case runs against (`--base-url`): URLs under it become relative in
    /// Gherkin and `${baseUrl}…` in the plan.
    pub base_url: Option<String>,
}

/// Gherkin step ids of the runner registry used here, with their phrases. The interfaces
/// crate checks every phrase against its registry (`--dry-run`).
pub const CASE_PHRASES: [(&str, &str, &str); 21] = [
    ("navigate", "I navigate to {string}", "navego a {string}"),
    // Spec 052 (C12): a recorded login and credential fills, by name (never a value).
    (
        "login",
        "I am logged in as {string}",
        "que inicié sesión como {string}",
    ),
    (
        "fill.credential.username",
        "I fill {string} with the username of credential {string}",
        "completo el campo {string} con el usuario de la credencial {string}",
    ),
    (
        "fill.credential.password",
        "I fill {string} with the password of credential {string}",
        "completo el campo {string} con la contraseña de la credencial {string}",
    ),
    (
        "fill.credential.totp",
        "I fill {string} with the TOTP code of credential {string}",
        "completo el campo {string} con el código TOTP de la credencial {string}",
    ),
    (
        "upload",
        "I upload {string} to {string}",
        "adjunto {string} en {string}",
    ),
    (
        "fill.secret",
        "I fill {string} with secret {secret}",
        "completo el campo {string} con el secreto {secret}",
    ),
    (
        "click.role",
        "I click the {role} {string}",
        "pulso el {role} {string}",
    ),
    (
        "click.button",
        "I click the button {string}",
        "pulso el botón {string}",
    ),
    ("click", "I click {string}", "hago clic en {string}"),
    ("press", "I press {key}", "pulso {key}"),
    (
        "select",
        "I select {string} in {string}",
        "selecciono {string} en {string}",
    ),
    ("hover", "I hover {string}", "paso el ratón por {string}"),
    ("see", "I see {string}", "aparece {string}"),
    (
        "expect.not_text",
        "I do not see {string}",
        "no aparece {string}",
    ),
    (
        "url.contains",
        "the URL contains {string}",
        "la URL contiene {string}",
    ),
    ("expect.url", "the URL is {string}", "la URL es {string}"),
    (
        "expect.title",
        "the title is {string}",
        "el título es {string}",
    ),
    (
        "expect.state",
        "the {role} {string} is {state}",
        "el {role} {string} está {state}",
    ),
    (
        "expect.value",
        "the field {string} has value {string}",
        "el campo {string} tiene el valor {string}",
    ),
    (
        "wait.element",
        "I wait for the {role} {string}",
        "espero al {role} {string}",
    ),
];

/// Reason codes of `review`/`unsupported`/`omitted` steps ([`case_reason_text`]).
pub const CASE_REASONS: [&str; 19] = [
    "readOnly",
    "failedInSource",
    "implicitWait",
    "coordinatesOnly",
    "selectorOnly",
    "noFieldName",
    "valueRedacted",
    "urlRedacted",
    "notInVocabulary",
    "textLocator",
    "roleByName",
    "fillAsClickType",
    "typedTextIsSecret",
    "backslash",
    "multiline",
    "auditFinding",
    "refOnly",
    "changesData",
    "notRepresentable",
];

/// One typed parameter of a Gherkin step.
/// A phrase id with its parameters.
type Phrase<'a> = (&'a str, Vec<Param>);

#[derive(Debug, Clone, PartialEq)]
enum Param {
    Str(String),
    Role(String),
    Key(String),
    Secret(String),
    State(ElementState),
}

impl Param {
    fn to_json(&self) -> Value {
        match self {
            Param::Str(v) => json!({"type": "string", "value": v}),
            Param::Role(v) => json!({"type": "role", "value": v}),
            Param::Key(v) => json!({"type": "key", "value": v}),
            Param::Secret(v) => json!({"type": "secret", "name": v}),
            Param::State(s) => json!({"type": "state", "value": s.as_str()}),
        }
    }
}

/// Why a string cannot be a `{string}` parameter (`None` when it can).
fn string_problem(text: &str) -> Option<&'static str> {
    if text.contains(REDACTED) || text.contains("%5Bredacted%5D") {
        Some("valueRedacted")
    } else if text.contains('\\') {
        Some("backslash")
    } else if text.chars().any(char::is_control) {
        Some("multiline")
    } else {
        None
    }
}

/// `{string}` as Gherkin text: double quotes, inner `"` escaped (the runner unescapes it).
fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\\\""))
}

fn key_text(key: &str) -> Option<String> {
    if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '+') {
        Some(key.to_string())
    } else if !key.is_empty() && !key.contains('"') && !key.chars().any(char::is_control) {
        Some(format!("\"{key}\""))
    } else {
        None
    }
}

fn state_word(locale: ReportLocale, state: ElementState) -> &'static str {
    match (locale, state) {
        (ReportLocale::En, s) => s.as_str(),
        (ReportLocale::Es, ElementState::Visible) => "visible",
        (ReportLocale::Es, ElementState::Hidden) => "oculto",
        (ReportLocale::Es, ElementState::Enabled) => "habilitado",
        (ReportLocale::Es, ElementState::Disabled) => "deshabilitado",
        (ReportLocale::Es, ElementState::Checked) => "marcado",
        (ReportLocale::Es, ElementState::Unchecked) => "desmarcado",
        (ReportLocale::Es, ElementState::Focused) => "enfocado",
        (ReportLocale::Es, ElementState::Editable) => "editable",
    }
}

/// Canonical secret name (same rule as the runner's `--secret NAME=VALUE`).
fn secret_name(field: &str) -> String {
    let name: String = field
        .trim()
        .to_ascii_uppercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let name = name.trim_matches('_').to_string();
    let mut collapsed = String::new();
    for c in name.chars() {
        if c == '_' && collapsed.ends_with('_') {
            continue;
        }
        collapsed.push(c);
    }
    collapsed.truncate(40);
    let collapsed = collapsed.trim_end_matches('_').to_string();
    if collapsed.is_empty() {
        "SECRET".into()
    } else {
        collapsed
    }
}

/// A locator a Gherkin step can say: role + accessible name, or a name alone.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    RoleName(String, String),
    Name(String, &'static str),
    Selector(String),
    Coordinates,
    RefOnly,
}

fn non_empty(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Locator choice: the recorded `locator`, then the element the command reached
/// (`data.target`), then a selector, then coordinates/ref.
fn choose_target(args: &Value, data: &Value) -> Target {
    let locator = &args["locator"];
    if locator.is_object() {
        if let (Some(role), Some(name)) = (non_empty(&locator["role"]), non_empty(&locator["name"]))
        {
            return Target::RoleName(role, name);
        }
        if let Some(name) = non_empty(&locator["name"]) {
            return Target::Name(name, "roleByName");
        }
        if let Some(text) = non_empty(&locator["text"]) {
            return Target::Name(text, "textLocator");
        }
    }
    let target = &data["target"];
    if let (Some(role), Some(name)) = (non_empty(&target["role"]), non_empty(&target["name"])) {
        return Target::RoleName(role, name);
    }
    if let Some(selector) = non_empty(&locator["selector"]).or_else(|| non_empty(&args["selector"]))
    {
        return Target::Selector(selector);
    }
    if args.get("ref").is_some() {
        return Target::RefOnly;
    }
    Target::Coordinates
}

/// The plan locator of a target (`None` for coordinates/ref).
fn plan_locator(target: &Target) -> Option<Value> {
    match target {
        Target::RoleName(role, name) => Some(json!({"role": role, "name": name})),
        Target::Name(name, "textLocator") => Some(json!({"text": name})),
        Target::Name(name, _) => Some(json!({"name": name})),
        Target::Selector(selector) => Some(json!({"selector": selector})),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Setup,
    Action,
    Assert,
}
impl Phase {
    fn code(self) -> &'static str {
        match self {
            Phase::Setup => "given",
            Phase::Action => "when",
            Phase::Assert => "then",
        }
    }
}

struct Builder {
    base_url: Option<String>,
    steps: Vec<Value>,
    plan: Vec<Value>,
    secrets: Vec<Value>,
    secret_names: BTreeSet<String>,
    url_secrets: u32,
    duration_ms: u64,
}

impl Builder {
    fn relative(&self, url: &str) -> Option<String> {
        let base = self.base_url.as_deref()?.trim_end_matches('/');
        let rest = url.strip_prefix(base)?;
        match rest.chars().next() {
            None => Some("/".into()),
            Some('/' | '?' | '#') => Some(rest.to_string()),
            _ => None,
        }
    }

    fn secret(&mut self, field: &str, kind: &str, seq: u64) -> String {
        let base = secret_name(field);
        let mut name = base.clone();
        let mut n = 2;
        while self.secret_names.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        self.secret_names.insert(name.clone());
        self.secrets.push(json!({
            "name": name,
            "variable": format!("secret_{name}"),
            "kind": kind,
            "field": field,
            "sourceSeq": seq,
        }));
        name
    }

    /// Add plan steps that parse as `PlanStep`; returns their indexes.
    fn plan_steps(&mut self, steps: Vec<Value>) -> Result<Vec<usize>, ()> {
        if steps
            .iter()
            .any(|step| serde_json::from_value::<PlanStep>(step.clone()).is_err())
            || self.plan.len() + steps.len() > MAX_PLAN_STEPS
        {
            return Err(());
        }
        let start = self.plan.len();
        self.plan.extend(steps);
        Ok((start..self.plan.len()).collect())
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        seq: u64,
        op: &str,
        phase: Phase,
        gherkin: Option<(&str, Vec<Param>)>,
        status: &str,
        reason: Option<&str>,
        plan: Vec<Value>,
        failed_in_source: bool,
    ) {
        // Safety net: a redacted or unsayable parameter never becomes a literal step.
        let (mut status, mut reason, mut gherkin) = (status, reason, gherkin);
        if let Some((_, params)) = &gherkin
            && let Some(problem) = params.iter().find_map(|param| match param {
                Param::Str(text) => string_problem(text),
                _ => None,
            })
        {
            status = "unsupported";
            reason = Some(problem);
            gherkin = None;
        }
        let plan_indexes = match self.plan_steps(plan) {
            Ok(indexes) => indexes,
            Err(()) => {
                if gherkin.is_none() {
                    reason = reason.or(Some("notRepresentable"));
                }
                Vec::new()
            }
        };
        self.steps.push(json!({
            "seq": seq,
            "op": op,
            "phase": phase.code(),
            "status": status,
            "reason": reason,
            "gherkin": gherkin.map(|(id, params)| json!({
                "id": id,
                "params": params.iter().map(Param::to_json).collect::<Vec<_>>(),
            })),
            "plan": plan_indexes,
            "failedInSource": failed_in_source,
        }));
    }

    fn omit(&mut self, seq: u64, op: &str, reason: &str, plan: Vec<Value>) {
        self.push(
            seq,
            op,
            Phase::Action,
            None,
            "omitted",
            Some(reason),
            plan,
            false,
        );
    }

    fn command(&mut self, seq: u64, op: &str, args: &Value, data: &Value, failed: bool) {
        match op {
            "navigate" => self.navigate(seq, args, failed),
            "login" => self.login(seq, args, failed),
            "click" | "hover" => self.click(seq, op, args, data, failed),
            "fill" | "type" => self.fill(seq, op, args, data, failed),
            "press" => {
                let key = args["key"].as_str().unwrap_or("");
                let plan = vec![json!({"op": "press", "key": key})];
                match key_text(key) {
                    Some(_) => self.push(
                        seq,
                        op,
                        Phase::Action,
                        Some(("press", vec![Param::Key(key.to_string())])),
                        "ok",
                        None,
                        plan,
                        failed,
                    ),
                    None => self.push(
                        seq,
                        op,
                        Phase::Action,
                        None,
                        "unsupported",
                        Some("notInVocabulary"),
                        plan,
                        failed,
                    ),
                }
            }
            "select" => self.select(seq, args, data, failed),
            "wait" => self.wait(seq, &args["condition"], args, failed),
            "expect" => self.expect(seq, args, failed),
            "upload" => {
                let file = args["files"][0].as_str().unwrap_or("").to_string();
                let field = non_empty(&data["target"]["name"]);
                let plan = vec![json!({"op": "upload", "files": args["files"]})];
                match field {
                    Some(field) if args["files"].as_array().is_some_and(|f| f.len() == 1) => self
                        .push(
                            seq,
                            op,
                            Phase::Action,
                            Some(("upload", vec![Param::Str(file), Param::Str(field)])),
                            "review",
                            Some("changesData"),
                            plan,
                            failed,
                        ),
                    _ => self.push(
                        seq,
                        op,
                        Phase::Action,
                        None,
                        "unsupported",
                        Some("noFieldName"),
                        plan,
                        failed,
                    ),
                }
            }
            "audit" => self.push(
                seq,
                op,
                Phase::Assert,
                None,
                "unsupported",
                Some("auditFinding"),
                Vec::new(),
                failed,
            ),
            "status" | "snapshot" | "find" | "text" | "html" | "meta" | "screenshot" | "pdf"
            | "resources" | "console" | "assets" | "frames" | "metrics" | "memory"
            | "space.claim" | "space.release" | "storage" | "cookies" | "activity" => {
                self.omit(seq, op, "readOnly", Vec::new())
            }
            _ => {
                // Anything else replays as its recorded plan step when it is one.
                let mut step = args.as_object().cloned().unwrap_or_default();
                step.insert("op".into(), json!(op));
                self.push(
                    seq,
                    op,
                    Phase::Action,
                    None,
                    "unsupported",
                    Some("notInVocabulary"),
                    vec![Value::Object(step)],
                    failed,
                );
            }
        }
    }

    fn navigate(&mut self, seq: u64, args: &Value, failed: bool) {
        let url = args["url"].as_str().unwrap_or("").to_string();
        let phase = if self.steps.iter().all(|s| s["phase"] == "given") {
            Phase::Setup
        } else {
            Phase::Action
        };
        if url.contains(REDACTED) || url.contains("%5Bredacted%5D") {
            self.url_secrets += 1;
            let name = self.secret(&format!("URL_{}", self.url_secrets), "url", seq);
            let plan = vec![json!({"op": "navigate", "url": format!("${{secret_{name}}}")})];
            self.push(
                seq,
                "navigate",
                phase,
                None,
                "unsupported",
                Some("urlRedacted"),
                plan,
                failed,
            );
            return;
        }
        let (text, plan_url) = match self.relative(&url) {
            Some(rest) => (rest.clone(), format!("${{baseUrl}}{rest}")),
            None => (url.clone(), url.clone()),
        };
        self.push(
            seq,
            "navigate",
            phase,
            Some(("navigate", vec![Param::Str(text)])),
            "ok",
            None,
            vec![json!({"op": "navigate", "url": plan_url})],
            failed,
        );
    }

    fn click(&mut self, seq: u64, op: &str, args: &Value, data: &Value, failed: bool) {
        let target = choose_target(args, data);
        let mut plan_step = Map::new();
        plan_step.insert("op".into(), json!(op));
        match plan_locator(&target) {
            Some(locator) => {
                plan_step.insert("locator".into(), locator);
            }
            None => {
                for key in ["x", "y", "ref"] {
                    if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
                        plan_step.insert(key.into(), v.clone());
                    }
                }
            }
        }
        if op == "click" {
            for key in ["button", "clickCount", "modifiers"] {
                if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
                    plan_step.insert(key.into(), v.clone());
                }
            }
        }
        let plan = vec![Value::Object(plan_step)];
        let plain_click = op == "click"
            && args.get("clickCount").is_none_or(|c| c == 1)
            && args.get("button").is_none_or(|b| b == "left");
        let (gherkin, status, reason) = match (&target, op) {
            (_, "click") if !plain_click => (None, "unsupported", Some("notInVocabulary")),
            (Target::RoleName(role, name), "click") if role == "button" => (
                Some(("click.button", vec![Param::Str(name.clone())])),
                "ok",
                None,
            ),
            (Target::RoleName(role, name), "click") if is_interactive_role(role) => (
                Some((
                    "click.role",
                    vec![Param::Role(role.clone()), Param::Str(name.clone())],
                )),
                "ok",
                None,
            ),
            (Target::RoleName(_, name), "click") => (
                Some(("click", vec![Param::Str(name.clone())])),
                "review",
                Some("roleByName"),
            ),
            (Target::Name(name, why), "click") => (
                Some(("click", vec![Param::Str(name.clone())])),
                "review",
                Some(*why),
            ),
            (Target::RoleName(_, name), "hover") => {
                (Some(("hover", vec![Param::Str(name.clone())])), "ok", None)
            }
            (Target::Name(name, why), "hover") => (
                Some(("hover", vec![Param::Str(name.clone())])),
                "review",
                Some(*why),
            ),
            (Target::Selector(_), _) => (None, "unsupported", Some("selectorOnly")),
            (Target::RefOnly, _) => (None, "unsupported", Some("refOnly")),
            _ => (None, "unsupported", Some("coordinatesOnly")),
        };
        self.push(
            seq,
            op,
            Phase::Action,
            gherkin,
            status,
            reason,
            plan,
            failed,
        );
    }

    /// Spec 052 (C12): `login` by credential name; the setup of what follows.
    fn login(&mut self, seq: u64, args: &Value, failed: bool) {
        let name = args["credential"].as_str().unwrap_or("").to_string();
        let phase = if self.steps.iter().all(|s| s["phase"] == "given") {
            Phase::Setup
        } else {
            Phase::Action
        };
        let mut step = json!({"op": "login", "credential": name});
        for key in ["verify", "timeoutMs"] {
            if let Some(value) = args.get(key).filter(|v| !v.is_null()) {
                step[key] = value.clone();
            }
        }
        self.push(
            seq,
            "login",
            phase,
            Some(("login", vec![Param::Str(name)])),
            "ok",
            None,
            vec![step],
            failed,
        );
    }

    /// Spec 052 (C12): a fill from a stored credential names the field and the credential;
    /// the plan keeps the recorded ref (a credential is only written into a known element).
    fn fill_credential(&mut self, seq: u64, args: &Value, data: &Value, failed: bool) {
        let credential = args["credential"].as_str().unwrap_or("").to_string();
        let value = args["field"].as_str().unwrap_or("");
        let mut step = json!({"op": "fill", "credential": credential, "field": value});
        if let Some(reference) = args.get("ref").filter(|v| !v.is_null()) {
            step["ref"] = reference.clone();
        }
        let id = match value {
            "username" => Some("fill.credential.username"),
            "password" => Some("fill.credential.password"),
            "totp" => Some("fill.credential.totp"),
            _ => None,
        };
        let field = match choose_target(args, data) {
            Target::RoleName(_, name) | Target::Name(name, _) => Some(name),
            _ => None,
        };
        match (id, field) {
            (Some(id), Some(field)) => self.push(
                seq,
                "fill",
                Phase::Action,
                Some((id, vec![Param::Str(field), Param::Str(credential)])),
                "review",
                Some("refOnly"),
                vec![step],
                failed,
            ),
            _ => self.push(
                seq,
                "fill",
                Phase::Action,
                None,
                "unsupported",
                Some("noFieldName"),
                vec![step],
                failed,
            ),
        }
    }

    fn fill(&mut self, seq: u64, op: &str, args: &Value, data: &Value, failed: bool) {
        if op == "fill" && args.get("credential").is_some_and(Value::is_string) {
            return self.fill_credential(seq, args, data, failed);
        }
        let target = choose_target(args, data);
        let field = match &target {
            Target::RoleName(_, name) | Target::Name(name, _) => Some(name.clone()),
            _ => None,
        };
        let Some(field) = field else {
            // Typed text alone, into whatever had the focus: the plan keeps it as a secret.
            let name = self.secret("TEXT", "text", seq);
            let mut step = json!({"op": op, "text": format!("${{secret_{name}}}")});
            if let Some(reference) = args.get("ref") {
                step["ref"] = reference.clone();
            }
            let reason = if op == "type" && args.get("ref").is_none() {
                "typedTextIsSecret"
            } else {
                "noFieldName"
            };
            self.push(
                seq,
                op,
                Phase::Action,
                None,
                "unsupported",
                Some(reason),
                vec![step],
                failed,
            );
            return;
        };
        let name = self.secret(&field, "text", seq);
        let locator = plan_locator(&target).unwrap_or_else(|| json!({"name": field}));
        let plan = vec![
            json!({"op": "click", "locator": locator}),
            json!({"op": "type", "text": format!("${{secret_{name}}}")}),
        ];
        self.push(
            seq,
            op,
            Phase::Action,
            Some(("fill.secret", vec![Param::Str(field), Param::Secret(name)])),
            "review",
            Some("fillAsClickType"),
            plan,
            failed,
        );
    }

    fn select(&mut self, seq: u64, args: &Value, data: &Value, failed: bool) {
        let target = choose_target(args, data);
        let option = non_empty(&args["label"]).or_else(|| non_empty(&args["value"]));
        let mut plan_step = json!({"op": "select"});
        for key in ["ref", "value", "label"] {
            if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
                plan_step[key] = v.clone();
            }
        }
        let field = match &target {
            Target::RoleName(_, name) | Target::Name(name, _) => Some(name.clone()),
            _ => None,
        };
        match (field, option) {
            (Some(field), Some(option)) => self.push(
                seq,
                "select",
                Phase::Action,
                Some(("select", vec![Param::Str(option), Param::Str(field)])),
                "review",
                Some("refOnly"),
                vec![plan_step],
                failed,
            ),
            _ => self.push(
                seq,
                "select",
                Phase::Action,
                None,
                "unsupported",
                Some("noFieldName"),
                vec![plan_step],
                failed,
            ),
        }
    }

    fn wait(&mut self, seq: u64, condition: &Value, args: &Value, failed: bool) {
        let mut plan_step = json!({"op": "wait", "condition": condition});
        for key in ["timeoutMs", "pollMs"] {
            if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
                plan_step[key] = v.clone();
            }
        }
        let plan = vec![plan_step];
        let kind = condition["kind"].as_str().unwrap_or("");
        let (gherkin, status, reason): (Option<Phrase>, &str, Option<&str>) = match kind {
            "text" => match non_empty(&condition["text"]) {
                Some(text) => (Some(("see", vec![Param::Str(text)])), "ok", None),
                None => (None, "unsupported", Some("notInVocabulary")),
            },
            "role" => match (non_empty(&condition["role"]), non_empty(&condition["name"])) {
                (Some(role), Some(name)) if is_interactive_role(&role) => (
                    Some(("wait.element", vec![Param::Role(role), Param::Str(name)])),
                    "ok",
                    None,
                ),
                _ => (None, "unsupported", Some("notInVocabulary")),
            },
            "url" => match non_empty(&condition["url"]) {
                Some(url) if condition["mode"] != "equals" => {
                    (Some(("url.contains", vec![Param::Str(url)])), "ok", None)
                }
                Some(url) => {
                    let text = self.relative(&url).unwrap_or(url);
                    (Some(("expect.url", vec![Param::Str(text)])), "ok", None)
                }
                None => (None, "unsupported", Some("notInVocabulary")),
            },
            "load" | "domReady" | "networkQuiet" => {
                self.omit(seq, "wait", "implicitWait", plan);
                return;
            }
            "selector" => (None, "unsupported", Some("selectorOnly")),
            _ => (None, "unsupported", Some("notInVocabulary")),
        };
        self.push(
            seq,
            "wait",
            Phase::Assert,
            gherkin,
            status,
            reason,
            plan,
            failed,
        );
    }

    fn expect(&mut self, seq: u64, args: &Value, failed: bool) {
        let assert = &args["assert"];
        let not = args["not"] == true;
        let mut plan_step = json!({"op": "expect"});
        for key in ["assert", "not", "timeoutMs", "pollMs"] {
            if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
                plan_step[key] = v.clone();
            }
        }
        if let Some(Value::Object(a)) = plan_step.get_mut("assert") {
            a.remove("updateBaseline");
        }
        let plan = vec![plan_step];
        let mode = assert["match"].as_str().unwrap_or("");
        let locator = &assert["locator"];
        let role_name = (non_empty(&locator["role"]), non_empty(&locator["name"]));
        let gherkin: Option<(&str, Vec<Param>)> = match assert["kind"].as_str().unwrap_or("") {
            "text"
                if !locator.is_object()
                    && assert["ignoreCase"] != true
                    && matches!(mode, "" | "contains") =>
            {
                non_empty(&assert["text"]).map(|text| {
                    (
                        if not { "expect.not_text" } else { "see" },
                        vec![Param::Str(text)],
                    )
                })
            }
            "url" if !not => non_empty(&assert["url"]).and_then(|url| match mode {
                "" | "contains" => Some(("url.contains", vec![Param::Str(url)])),
                "equals" | "exact" => {
                    let text = self.relative(&url).unwrap_or(url);
                    Some(("expect.url", vec![Param::Str(text)]))
                }
                _ => None,
            }),
            "title" if !not && matches!(mode, "equals" | "exact") => {
                non_empty(&assert["title"]).map(|title| ("expect.title", vec![Param::Str(title)]))
            }
            "state" if !not => match (
                role_name,
                serde_json::from_value::<ElementState>(assert["state"].clone()),
            ) {
                ((Some(role), Some(name)), Ok(state)) if is_interactive_role(&role) => Some((
                    "expect.state",
                    vec![Param::Role(role), Param::Str(name), Param::State(state)],
                )),
                _ => None,
            },
            "value" if !not && matches!(mode, "" | "exact" | "equals") => {
                match (role_name.1.clone(), assert["value"].as_str()) {
                    (Some(field), Some(value)) => Some((
                        "expect.value",
                        vec![Param::Str(field), Param::Str(value.to_string())],
                    )),
                    _ => None,
                }
            }
            _ => None,
        };
        match gherkin {
            Some(g) => self.push(
                seq,
                "expect",
                Phase::Assert,
                Some(g),
                "ok",
                None,
                plan,
                failed,
            ),
            None => {
                let reason = if locator.get("ref").is_some() {
                    "refOnly"
                } else {
                    "notInVocabulary"
                };
                self.push(
                    seq,
                    "expect",
                    Phase::Assert,
                    None,
                    "unsupported",
                    Some(reason),
                    plan,
                    failed,
                )
            }
        }
    }
}

/// The seq the case ends at, from the options (see [`PromoteOptions`]).
fn resolve_until(
    commands: &[&Value],
    options: &PromoteOptions,
) -> Result<(u64, Option<Value>), CommandError> {
    let not_found = |what: String| {
        CommandError::new(
            "CASE_SOURCE_NOT_FOUND",
            format!("{what} is not in the timeline"),
        )
    };
    if let Some(finding) = &options.finding {
        for entry in commands {
            if let Some(found) = entry["data"]["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|f| f["findingId"] == finding.as_str())
            {
                return Ok((entry["seq"].as_u64().unwrap_or(0), Some(found.clone())));
            }
        }
        return Err(not_found(format!("finding {finding:?}")));
    }
    if let Some(seq) = options.until_seq {
        return if commands.iter().any(|e| e["seq"] == seq) {
            Ok((seq, None))
        } else {
            Err(not_found(format!("command #{seq}")))
        };
    }
    let failed = commands
        .iter()
        .find(|e| e["ok"] == false || e["data"]["assertion"]["passed"] == false);
    let last = failed.or(commands.last()).ok_or_else(|| {
        CommandError::new("CASE_EMPTY", "the timeline has no commands to promote")
    })?;
    Ok((last["seq"].as_u64().unwrap_or(0), None))
}

/// Single-line name for Feature/Scenario.
fn one_line(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() || c == '#' { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(120).collect()
}

/// Build the case from an evidence timeline (see the module docs).
pub fn promote_case(timeline: &Value, options: &PromoteOptions) -> Result<Value, CommandError> {
    if let Some(base) = &options.base_url
        && !(base.starts_with("http://") || base.starts_with("https://"))
    {
        return Err(CommandError::invalid_argument(
            "base URL must start with http:// or https://",
        ));
    }
    let mut entries: Vec<&Value> = timeline["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    entries.sort_by_key(|e| e["seq"].as_u64().unwrap_or(0));
    let commands: Vec<&Value> = entries
        .iter()
        .copied()
        .filter(|e| e["kind"] == "command")
        .collect();
    let (until, finding) = resolve_until(&commands, options)?;
    let mut b = Builder {
        base_url: options.base_url.clone(),
        steps: Vec::new(),
        plan: Vec::new(),
        secrets: Vec::new(),
        secret_names: BTreeSet::new(),
        url_secrets: 0,
        duration_ms: 0,
    };
    let session = timeline["session"].as_str().unwrap_or("");
    let first = commands
        .first()
        .and_then(|e| e["seq"].as_u64())
        .unwrap_or(0);
    for entry in commands
        .iter()
        .filter(|e| e["seq"].as_u64().unwrap_or(0) <= until)
    {
        let seq = entry["seq"].as_u64().unwrap_or(0);
        let op = entry["op"].as_str().unwrap_or("");
        let ok = entry["ok"] == true;
        let empty = json!({});
        let args = entry.get("args").unwrap_or(&empty);
        let data = entry.get("data").unwrap_or(&empty);
        b.duration_ms += entry["durationMs"].as_u64().unwrap_or(0);
        if !ok && seq != until {
            b.omit(seq, op, "failedInSource", Vec::new());
            continue;
        }
        let failed = !ok || data["assertion"]["passed"] == false;
        match op {
            "act" => {
                let action = &args["action"];
                let kind = action["kind"].as_str().unwrap_or("");
                b.command(seq, kind, action, data, failed);
                if let Some(condition) = args.get("wait").filter(|w| !w.is_null()) {
                    b.wait(seq, condition, args, failed);
                }
            }
            "plan" => {
                let recorded = args
                    .as_object()
                    .is_some_and(|map| plan_steps_recorded_values(&commands, entry, map));
                if recorded {
                    b.omit(seq, op, "readOnly", Vec::new());
                    continue;
                }
                for step in args["steps"].as_array().into_iter().flatten() {
                    let op = step["op"].as_str().unwrap_or("");
                    b.command(seq, op, step, &json!({}), failed);
                }
            }
            "audit" if finding.is_some() && seq == until => {
                b.command(seq, op, args, data, failed);
            }
            "audit" => b.omit(seq, op, "readOnly", Vec::new()),
            _ => b.command(seq, op, args, data, failed),
        }
    }
    if b.steps.iter().all(|s| s["gherkin"].is_null()) && b.plan.is_empty() {
        return Err(CommandError::new(
            "CASE_EMPTY",
            "no recorded command up to that point can be replayed",
        ));
    }
    let name = options
        .name
        .as_deref()
        .map(one_line)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| match &finding {
            Some(f) => one_line(&format!(
                "{} {}",
                f["ruleId"].as_str().unwrap_or("finding"),
                f["summary"].as_str().unwrap_or("")
            )),
            None => format!("Evidence {} {first}–{until}", short_id(session)),
        });
    let deadline = b
        .duration_ms
        .saturating_mul(2)
        .saturating_add(10_000)
        .clamp(1, MAX_PLAN_DEADLINE_MS);
    let mut plan = json!({"deadlineMs": deadline, "stopOnError": true, "steps": b.plan});
    if let Some(base) = &options.base_url {
        plan["variables"] = json!({"baseUrl": base.trim_end_matches('/')});
    }
    let pick = |status: &str| -> Vec<Value> {
        b.steps
            .iter()
            .filter(|s| s["status"] == status)
            .map(|s| json!({"seq": s["seq"], "op": s["op"], "reason": s["reason"]}))
            .collect()
    };
    let review = pick("review");
    let unsupported = pick("unsupported");
    let omitted = pick("omitted");
    Ok(json!({
        "schema": CASE_SCHEMA,
        "name": name,
        "automatic": false,
        "source": {"session": session, "space": timeline["space"], "fromSeq": first,
                   "untilSeq": until, "finding": finding.as_ref().map(|f| f["findingId"].clone())},
        "baseUrl": options.base_url.as_deref().map(|b| b.trim_end_matches('/')),
        "steps": b.steps,
        "plan": plan,
        "secrets": b.secrets,
        "review": review,
        "unsupported": unsupported,
        "omitted": omitted,
    }))
}

fn short_id(session: &str) -> &str {
    session.get(..8).unwrap_or(session)
}

/// Spec 032 rule on (`&Value`) timeline entries: the commands right before `plan` are its
/// own steps.
fn plan_steps_recorded_values(
    commands: &[&Value],
    plan: &Value,
    args: &Map<String, Value>,
) -> bool {
    let step_ops: Vec<&str> = args
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|step| step.get("op").and_then(Value::as_str))
        .collect();
    let plan_seq = plan["seq"].as_u64().unwrap_or(0);
    let plan_at = plan["atMs"].as_u64().unwrap_or(0);
    let before: Vec<&&Value> = commands
        .iter()
        .filter(|inner| inner["seq"].as_u64().unwrap_or(0) < plan_seq)
        .collect();
    (1..=step_ops.len().min(before.len())).rev().any(|count| {
        let run = &before[before.len() - count..];
        run.iter()
            .all(|inner| inner["atMs"].as_u64().unwrap_or(0) >= plan_at)
            && run
                .iter()
                .zip(&step_ops)
                .all(|(inner, op)| inner["op"] == *op)
    })
}

fn phrase(id: &str, locale: ReportLocale) -> &'static str {
    CASE_PHRASES
        .iter()
        .find(|(pid, _, _)| *pid == id)
        .map(|(_, en, es)| match locale {
            ReportLocale::En => *en,
            ReportLocale::Es => *es,
        })
        .unwrap_or("")
}

/// The Gherkin text of one step of a case (`None` when it has none).
pub fn case_step_text(step: &Value, locale: ReportLocale) -> Option<String> {
    let gherkin = step.get("gherkin").filter(|g| !g.is_null())?;
    let template = phrase(gherkin["id"].as_str()?, locale);
    let mut params = gherkin["params"].as_array()?.iter();
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = rest[open..].find('}')? + open;
        let param = params.next()?;
        let text = match param["type"].as_str()? {
            "string" => {
                let value = param["value"].as_str()?;
                if string_problem(value).is_some() {
                    return None;
                }
                quote(value)
            }
            "role" => param["value"].as_str()?.to_string(),
            "key" => key_text(param["value"].as_str()?)?,
            "secret" => param["name"].as_str()?.to_string(),
            "state" => {
                state_word(locale, serde_json::from_value(param["value"].clone()).ok()?).to_string()
            }
            _ => return None,
        };
        out.push_str(&text);
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Localized text of a case reason code (unknown codes pass through).
pub fn case_reason_text(locale: ReportLocale, code: &str) -> String {
    let (en, es) = match code {
        "readOnly" => (
            "read-only observation, not replayed",
            "observación de solo lectura, no se repite",
        ),
        "failedInSource" => (
            "failed in the recorded session, left out",
            "falló en la sesión grabada, se deja fuera",
        ),
        "implicitWait" => (
            "load wait, implicit in the next step",
            "espera de carga, implícita en el paso siguiente",
        ),
        "coordinatesOnly" => (
            "only coordinates were recorded: add a locator",
            "solo se grabaron coordenadas: añade un localizador",
        ),
        "selectorOnly" => (
            "only a CSS selector: the plan keeps it, Gherkin needs a role and name",
            "solo un selector CSS: el plan lo conserva, Gherkin necesita rol y nombre",
        ),
        "noFieldName" => (
            "the field has no accessible name",
            "el campo no tiene nombre accesible",
        ),
        "valueRedacted" => (
            "the value was redacted in the evidence: write it again",
            "el valor se redactó en la evidencia: vuelve a escribirlo",
        ),
        "urlRedacted" => (
            "the URL was redacted in the evidence: supply it as a secret",
            "la URL se redactó en la evidencia: dala como secreto",
        ),
        "notInVocabulary" => (
            "no Gherkin step says this: the plan keeps it",
            "ningún paso Gherkin lo expresa: el plan lo conserva",
        ),
        "textLocator" => (
            "located by visible text, matched as the accessible name",
            "localizado por texto visible, se busca como nombre accesible",
        ),
        "roleByName" => (
            "located by accessible name only",
            "localizado solo por nombre accesible",
        ),
        "fillAsClickType" => (
            "typed value is a secret; check the field and supply it",
            "el valor escrito es un secreto; revisa el campo y dalo",
        ),
        "typedTextIsSecret" => (
            "typed text without a field: the plan keeps it as a secret",
            "texto escrito sin campo: el plan lo conserva como secreto",
        ),
        "backslash" => (
            "text with a backslash cannot be a step string",
            "un texto con barra invertida no puede ir en un paso",
        ),
        "multiline" => (
            "multi-line text cannot be a step string",
            "un texto de varias líneas no puede ir en un paso",
        ),
        "auditFinding" => (
            "audit finding: check it with the audit command",
            "hallazgo de auditoría: compruébalo con el comando audit",
        ),
        "refOnly" => (
            "element from the source session: check the locator",
            "elemento de la sesión de origen: revisa el localizador",
        ),
        "changesData" => (
            "changes data: run only against a test environment",
            "cambia datos: ejecútalo solo en un entorno de pruebas",
        ),
        "notRepresentable" => (
            "cannot be written as a plan step",
            "no se puede escribir como paso de plan",
        ),
        other => (other, other),
    };
    match locale {
        ReportLocale::En => en.to_string(),
        ReportLocale::Es => es.to_string(),
    }
}

/// The `.feature` text of a case in `locale`. Steps without a Gherkin form stay as
/// `# UNSUPPORTED`/`# SIN PASO` comments, steps to check carry a `# REVIEW`/`# REVISAR`
/// comment, and omitted steps a `# OMITTED`/`# OMITIDO` one: nothing is dropped silently.
pub fn case_feature(case: &Value, locale: ReportLocale) -> String {
    let es = locale == ReportLocale::Es;
    let mut out = String::new();
    if es {
        out.push_str("# language: es\n");
    }
    let source = &case["source"];
    let secrets: Vec<String> = case["secrets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["name"].as_str())
        .map(|n| format!("--secret {n}=…"))
        .collect();
    let session = source["session"].as_str().unwrap_or("");
    if es {
        out.push_str(&format!(
            "# Generado por Nautaz desde la sesión de evidencia {session} (#{}–#{}).\n# Revísalo antes de ejecutarlo: nada se ejecuta solo.\n",
            source["fromSeq"], source["untilSeq"]
        ));
    } else {
        out.push_str(&format!(
            "# Generated by Nautaz from evidence session {session} (#{}–#{}).\n# Review it before running it: nothing runs by itself.\n",
            source["fromSeq"], source["untilSeq"]
        ));
    }
    if let Some(base) = case["baseUrl"].as_str() {
        out.push_str(&format!("# --base-url {base}\n"));
    }
    if !secrets.is_empty() {
        out.push_str(&format!(
            "# {}: {}\n",
            if es { "Secretos" } else { "Secrets" },
            secrets.join(" ")
        ));
    }
    let name = one_line(case["name"].as_str().unwrap_or("Case"));
    let (feature, scenario) = if es {
        ("Característica", "Escenario")
    } else {
        ("Feature", "Scenario")
    };
    out.push_str(&format!("{feature}: {name}\n\n  {scenario}: {name}\n"));
    let mut last_phase = "";
    let mut wrote_step = false;
    for step in case["steps"].as_array().into_iter().flatten() {
        let seq = step["seq"].as_u64().unwrap_or(0);
        let op = step["op"].as_str().unwrap_or("");
        let reason = step["reason"]
            .as_str()
            .map(|r| case_reason_text(locale, r))
            .unwrap_or_default();
        let text = case_step_text(step, locale);
        let status = step["status"].as_str().unwrap_or("");
        let label = match (status, text.is_some(), es) {
            ("omitted", _, false) => Some("OMITTED"),
            ("omitted", _, true) => Some("OMITIDO"),
            (_, false, false) => Some("UNSUPPORTED"),
            (_, false, true) => Some("SIN PASO"),
            ("review", true, false) => Some("REVIEW"),
            ("review", true, true) => Some("REVISAR"),
            _ => None,
        };
        if let Some(label) = label {
            out.push_str(&format!("    # {label} #{seq} {op}: {reason}\n"));
        }
        let Some(text) = text else { continue };
        let phase = step["phase"].as_str().unwrap_or("when");
        let keyword = match (phase == last_phase && wrote_step, phase, es) {
            (true, _, false) => "And",
            (true, _, true) => "Y",
            (false, "given", false) => "Given",
            (false, "given", true) => "Dado",
            (false, "then", false) => "Then",
            (false, "then", true) => "Entonces",
            (false, _, false) => "When",
            (false, _, true) => "Cuando",
        };
        out.push_str(&format!("    {keyword} {text}\n"));
        last_phase = phase;
        wrote_step = true;
    }
    out
}

#[cfg(test)]
#[path = "promote_tests.rs"]
mod tests;
