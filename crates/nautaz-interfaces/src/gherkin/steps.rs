//! Spec 025 D1/D4: the static step registry. Every phrase is a Cucumber Expression with
//! typed parameters; a step resolves to exactly one definition or fails with
//! `UNKNOWN_STEP` (with suggestions) / `AMBIGUOUS_STEP`. The overlap check runs on a
//! canonical corpus at load time and in tests.

use super::aliases::{self, Alias};
use super::args::{self, ArgKind, FormRow, StepArgument};
use super::expr::{self, Capture, Compiled};
use super::params::{self, Arg, PARAM_TYPES};
use super::suggest;
use nautaz_protocol::{CommandError, CredentialField, ElementState, Viewport};
use serde_json::{Map, Value, json};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lang {
    En,
    Es,
}

impl Lang {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
        }
    }
}

/// What a step does, already typed and validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepAction {
    CleanSpace {
        width: u32,
        height: u32,
    },
    Fixture {
        path: String,
    },
    Navigate {
        url: String,
    },
    Fill {
        field: String,
        value: String,
    },
    FillSecret {
        field: String,
        secret: String,
    },
    ClickButton {
        name: String,
    },
    ClickRole {
        role: String,
        name: String,
    },
    Click {
        name: String,
    },
    Type {
        text: String,
    },
    Press {
        key: String,
    },
    See {
        text: String,
    },
    UrlContains {
        text: String,
    },
    WaitMs {
        ms: u64,
    },
    Capture,
    NoConsoleErrors,
    Select {
        option: String,
        field: String,
    },
    Check {
        name: String,
    },
    Uncheck {
        name: String,
    },
    Hover {
        name: String,
    },
    Drag {
        from: String,
        to: String,
    },
    Upload {
        file: String,
        field: String,
    },
    WaitElement {
        role: String,
        name: String,
    },
    ExpectVisible {
        role: String,
        name: String,
    },
    NotSee {
        text: String,
    },
    ExpectState {
        role: String,
        name: String,
        state: ElementState,
    },
    ExpectValue {
        field: String,
        value: String,
    },
    ExpectCount {
        count: u32,
        role: String,
    },
    UrlIs {
        url: String,
    },
    TitleIs {
        title: String,
    },
    FormFill {
        rows: Vec<FormRow>,
    },
    SeeRows {
        rows: Vec<Vec<String>>,
    },
    TypeDoc {
        text: String,
    },
    RunPlan {
        params: Map<String, Value>,
    },
    /// Spec 052 (C12): `login` with a stored credential of the user's vault.
    Login {
        credential: String,
    },
    /// Spec 052 (C12): one value of a stored credential into a field by its name.
    FillCredential {
        field: String,
        credential: String,
        value: CredentialField,
    },
    /// Spec 053 (H10): a person takes over the page (CAPTCHA, 2FA, payment) and returns
    /// it; the runner requests a handoff and waits. In CI (`--ci`) it fails at once.
    Handoff {
        reason: String,
    },
    /// Spec 031 R1: a declarative alias, already expanded into built-in steps.
    Alias {
        id: String,
        steps: Vec<AliasStep>,
    },
}

/// One expanded step of an alias: the phrase with its parameters filled, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasStep {
    pub text: String,
    pub action: StepAction,
}

/// Converted parameters plus the step argument handed to a definition's builder.
pub struct Args<'a> {
    pub values: Vec<Arg>,
    pub argument: Option<&'a StepArgument>,
}

impl Args<'_> {
    fn text(&self, index: usize) -> String {
        match &self.values[index] {
            Arg::Text(text) | Arg::Word(text) | Arg::Role(text) | Arg::Key(text) => text.clone(),
            Arg::Secret(name) => name.clone(),
            other => format!("{other:?}"),
        }
    }
    fn int(&self, index: usize) -> i64 {
        match self.values[index] {
            Arg::Int(value) => value,
            _ => 0,
        }
    }
    fn ms(&self, index: usize) -> u64 {
        match self.values[index] {
            Arg::DurationMs(ms) => ms,
            _ => 0,
        }
    }
    fn state(&self, index: usize) -> ElementState {
        match self.values[index] {
            Arg::State(state) => state,
            _ => ElementState::Visible,
        }
    }
    fn table(&self) -> &[Vec<String>] {
        match self.argument {
            Some(StepArgument::Table(rows)) => rows,
            _ => &[],
        }
    }
    fn docstring(&self) -> (&str, Option<&str>) {
        match self.argument {
            Some(StepArgument::DocString {
                content,
                media_type,
            }) => (content, media_type.as_deref()),
            _ => ("", None),
        }
    }
}

type Build = fn(&Args) -> Result<StepAction, CommandError>;

/// One registered phrase. ES and EN phrases of one action share `id` and `build`.
#[derive(Clone, Copy)]
pub struct StepDef {
    pub id: &'static str,
    pub lang: Lang,
    pub expression: &'static str,
    pub argument: ArgKind,
    pub build: Build,
    /// Spec 031 R1: index into `Registry::aliases` for an alias definition.
    pub alias: Option<usize>,
}

impl std::fmt::Debug for StepDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}: {}", self.id, self.lang.as_str(), self.expression)
    }
}

fn invalid_param(message: impl Into<String>) -> CommandError {
    CommandError::new("INVALID_STEP_PARAMETER", message)
}

fn clean_space(args: &Args) -> Result<StepAction, CommandError> {
    let (width, height) = (args.int(0), args.int(1));
    let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
        return Err(invalid_param("viewport size must be positive"));
    };
    Viewport { width, height }
        .validate()
        .map_err(|error| invalid_param(format!("invalid viewport: {error}")))?;
    Ok(StepAction::CleanSpace { width, height })
}

fn click_role(args: &Args) -> Result<StepAction, CommandError> {
    let (role, name) = (args.text(0), args.text(1));
    Ok(if role == "button" {
        StepAction::ClickButton { name }
    } else {
        StepAction::ClickRole { role, name }
    })
}

fn expect_count(args: &Args) -> Result<StepAction, CommandError> {
    let count = u32::try_from(args.int(0))
        .ok()
        .filter(|count| *count <= 10_000)
        .ok_or_else(|| invalid_param("count must be 0..=10000"))?;
    Ok(StepAction::ExpectCount {
        count,
        role: args.text(1),
    })
}

fn def(
    id: &'static str,
    lang: Lang,
    expression: &'static str,
    argument: ArgKind,
    build: Build,
) -> StepDef {
    StepDef {
        id,
        lang,
        expression,
        argument,
        build,
        alias: None,
    }
}

/// Never called: alias actions are built by the registry from the alias file.
fn alias_build(_: &Args) -> Result<StepAction, CommandError> {
    Err(CommandError::new(
        "GHERKIN_REGISTRY",
        "alias definitions are expanded by the registry",
    ))
}

/// Spec 053 (H01): the reason a person reads, checked at load time (`--dry-run`).
fn handoff_reason(text: &str) -> Result<String, CommandError> {
    nautaz_protocol::sanitize_handoff_reason(text)
        .map_err(|error| invalid_param(format!("handoff reason: {}", error.message)))
}

fn fill_credential(a: &Args<'_>, value: CredentialField) -> StepAction {
    StepAction::FillCredential {
        field: a.text(0),
        credential: a.text(1),
        value,
    }
}

/// The vocabulary, in a stable order (`--list-steps` keeps it).
pub fn definitions() -> Vec<StepDef> {
    use ArgKind::{DocString, None as NoArg, Table};
    use Lang::{En, Es};
    vec![
        def(
            "space.clean",
            En,
            "a clean space of {int} by {int}",
            NoArg,
            clean_space,
        ),
        def(
            "space.clean",
            Es,
            "un espacio limpio de {int} por {int}",
            NoArg,
            clean_space,
        ),
        def("fixture", En, "the fixture app at {string}", NoArg, |a| {
            Ok(StepAction::Fixture { path: a.text(0) })
        }),
        def(
            "fixture",
            Es,
            "la aplicación de fixture en {string}",
            NoArg,
            |a| Ok(StepAction::Fixture { path: a.text(0) }),
        ),
        def("navigate", En, "I navigate to {string}", NoArg, |a| {
            Ok(StepAction::Navigate { url: a.text(0) })
        }),
        def("navigate", Es, "navego a {string}", NoArg, |a| {
            Ok(StepAction::Navigate { url: a.text(0) })
        }),
        def("fill", En, "I fill {string} with {string}", NoArg, |a| {
            Ok(StepAction::Fill {
                field: a.text(0),
                value: a.text(1),
            })
        }),
        def(
            "fill",
            Es,
            "completo el campo {string} con {string}",
            NoArg,
            |a| {
                Ok(StepAction::Fill {
                    field: a.text(0),
                    value: a.text(1),
                })
            },
        ),
        def(
            "fill.secret",
            En,
            "I fill {string} with secret {secret}",
            NoArg,
            |a| {
                Ok(StepAction::FillSecret {
                    field: a.text(0),
                    secret: a.text(1),
                })
            },
        ),
        def(
            "fill.secret",
            Es,
            "completo el campo {string} con el secreto {secret}",
            NoArg,
            |a| {
                Ok(StepAction::FillSecret {
                    field: a.text(0),
                    secret: a.text(1),
                })
            },
        ),
        def(
            "click.role",
            En,
            "I click the {role} {string}",
            NoArg,
            click_role,
        ),
        def("click.role", Es, "pulso el botón {string}", NoArg, |a| {
            Ok(StepAction::ClickButton { name: a.text(0) })
        }),
        def(
            "click.role",
            Es,
            "pulso el {role} {string}",
            NoArg,
            click_role,
        ),
        def("click", En, "I click {string}", NoArg, |a| {
            Ok(StepAction::Click { name: a.text(0) })
        }),
        def("click", Es, "hago clic en {string}", NoArg, |a| {
            Ok(StepAction::Click { name: a.text(0) })
        }),
        def("type", En, "I type {string}", NoArg, |a| {
            Ok(StepAction::Type { text: a.text(0) })
        }),
        def("type", Es, "escribo {string}", NoArg, |a| {
            Ok(StepAction::Type { text: a.text(0) })
        }),
        def("press", En, "I press {key}", NoArg, |a| {
            Ok(StepAction::Press { key: a.text(0) })
        }),
        def("press", Es, "pulso {key}", NoArg, |a| {
            Ok(StepAction::Press { key: a.text(0) })
        }),
        def("see", En, "I see {string}", NoArg, |a| {
            Ok(StepAction::See { text: a.text(0) })
        }),
        def("see", Es, "aparece {string}", NoArg, |a| {
            Ok(StepAction::See { text: a.text(0) })
        }),
        def(
            "url.contains",
            En,
            "the URL contains {string}",
            NoArg,
            |a| Ok(StepAction::UrlContains { text: a.text(0) }),
        ),
        def("url.contains", Es, "la URL contiene {string}", NoArg, |a| {
            Ok(StepAction::UrlContains { text: a.text(0) })
        }),
        def("wait", En, "I wait {duration}", NoArg, |a| {
            Ok(StepAction::WaitMs { ms: a.ms(0) })
        }),
        def("wait", Es, "espero {duration}", NoArg, |a| {
            Ok(StepAction::WaitMs { ms: a.ms(0) })
        }),
        def("capture", En, "I capture evidence", NoArg, |_| {
            Ok(StepAction::Capture)
        }),
        def("capture", Es, "capturo evidencia", NoArg, |_| {
            Ok(StepAction::Capture)
        }),
        def(
            "console.clean",
            En,
            "there are no unexpected JavaScript errors",
            NoArg,
            |_| Ok(StepAction::NoConsoleErrors),
        ),
        def(
            "console.clean",
            Es,
            "no hay errores JavaScript no permitidos",
            NoArg,
            |_| Ok(StepAction::NoConsoleErrors),
        ),
        // New in spec 025.
        def("select", En, "I select {string} in {string}", NoArg, |a| {
            Ok(StepAction::Select {
                option: a.text(0),
                field: a.text(1),
            })
        }),
        def(
            "select",
            Es,
            "selecciono {string} en {string}",
            NoArg,
            |a| {
                Ok(StepAction::Select {
                    option: a.text(0),
                    field: a.text(1),
                })
            },
        ),
        def("check", En, "I check {string}", NoArg, |a| {
            Ok(StepAction::Check { name: a.text(0) })
        }),
        def("check", Es, "marco {string}", NoArg, |a| {
            Ok(StepAction::Check { name: a.text(0) })
        }),
        def("uncheck", En, "I uncheck {string}", NoArg, |a| {
            Ok(StepAction::Uncheck { name: a.text(0) })
        }),
        def("uncheck", Es, "desmarco {string}", NoArg, |a| {
            Ok(StepAction::Uncheck { name: a.text(0) })
        }),
        def("hover", En, "I hover {string}", NoArg, |a| {
            Ok(StepAction::Hover { name: a.text(0) })
        }),
        def("hover", Es, "paso el ratón por {string}", NoArg, |a| {
            Ok(StepAction::Hover { name: a.text(0) })
        }),
        def("drag", En, "I drag {string} to {string}", NoArg, |a| {
            Ok(StepAction::Drag {
                from: a.text(0),
                to: a.text(1),
            })
        }),
        def("drag", Es, "arrastro {string} hasta {string}", NoArg, |a| {
            Ok(StepAction::Drag {
                from: a.text(0),
                to: a.text(1),
            })
        }),
        def("upload", En, "I upload {string} to {string}", NoArg, |a| {
            Ok(StepAction::Upload {
                file: a.text(0),
                field: a.text(1),
            })
        }),
        def("upload", Es, "adjunto {string} en {string}", NoArg, |a| {
            Ok(StepAction::Upload {
                file: a.text(0),
                field: a.text(1),
            })
        }),
        def(
            "wait.element",
            En,
            "I wait for the {role} {string}",
            NoArg,
            |a| {
                Ok(StepAction::WaitElement {
                    role: a.text(0),
                    name: a.text(1),
                })
            },
        ),
        def(
            "wait.element",
            Es,
            "espero al {role} {string}",
            NoArg,
            |a| {
                Ok(StepAction::WaitElement {
                    role: a.text(0),
                    name: a.text(1),
                })
            },
        ),
        def(
            "expect.visible",
            En,
            "I see the {role} {string}",
            NoArg,
            |a| {
                Ok(StepAction::ExpectVisible {
                    role: a.text(0),
                    name: a.text(1),
                })
            },
        ),
        def("expect.visible", Es, "veo el {role} {string}", NoArg, |a| {
            Ok(StepAction::ExpectVisible {
                role: a.text(0),
                name: a.text(1),
            })
        }),
        def("expect.not_text", En, "I do not see {string}", NoArg, |a| {
            Ok(StepAction::NotSee { text: a.text(0) })
        }),
        def("expect.not_text", Es, "no aparece {string}", NoArg, |a| {
            Ok(StepAction::NotSee { text: a.text(0) })
        }),
        def(
            "expect.state",
            En,
            "the {role} {string} is {state}",
            NoArg,
            |a| {
                Ok(StepAction::ExpectState {
                    role: a.text(0),
                    name: a.text(1),
                    state: a.state(2),
                })
            },
        ),
        def(
            "expect.state",
            Es,
            "el {role} {string} está {state}",
            NoArg,
            |a| {
                Ok(StepAction::ExpectState {
                    role: a.text(0),
                    name: a.text(1),
                    state: a.state(2),
                })
            },
        ),
        def(
            "expect.value",
            En,
            "the field {string} has value {string}",
            NoArg,
            |a| {
                Ok(StepAction::ExpectValue {
                    field: a.text(0),
                    value: a.text(1),
                })
            },
        ),
        def(
            "expect.value",
            Es,
            "el campo {string} tiene el valor {string}",
            NoArg,
            |a| {
                Ok(StepAction::ExpectValue {
                    field: a.text(0),
                    value: a.text(1),
                })
            },
        ),
        def(
            "expect.count",
            En,
            "I see {int} elements with role {role}",
            NoArg,
            expect_count,
        ),
        def(
            "expect.count",
            Es,
            "veo {int} elementos con rol {role}",
            NoArg,
            expect_count,
        ),
        def("expect.url", En, "the URL is {string}", NoArg, |a| {
            Ok(StepAction::UrlIs { url: a.text(0) })
        }),
        def("expect.url", Es, "la URL es {string}", NoArg, |a| {
            Ok(StepAction::UrlIs { url: a.text(0) })
        }),
        def("expect.title", En, "the title is {string}", NoArg, |a| {
            Ok(StepAction::TitleIs { title: a.text(0) })
        }),
        def("expect.title", Es, "el título es {string}", NoArg, |a| {
            Ok(StepAction::TitleIs { title: a.text(0) })
        }),
        def("form.fill", En, "I fill the form:", Table, |a| {
            Ok(StepAction::FormFill {
                rows: args::form_rows(a.table())?,
            })
        }),
        def("form.fill", Es, "completo el formulario:", Table, |a| {
            Ok(StepAction::FormFill {
                rows: args::form_rows(a.table())?,
            })
        }),
        def("rows.see", En, "I see the rows:", Table, |a| {
            Ok(StepAction::SeeRows {
                rows: args::expected_rows(a.table())?,
            })
        }),
        def("rows.see", Es, "veo las filas:", Table, |a| {
            Ok(StepAction::SeeRows {
                rows: args::expected_rows(a.table())?,
            })
        }),
        def("type.doc", En, "I type:", DocString, |a| {
            Ok(StepAction::TypeDoc {
                text: args::typed_text(a.docstring().0)?,
            })
        }),
        def("type.doc", Es, "escribo:", DocString, |a| {
            Ok(StepAction::TypeDoc {
                text: args::typed_text(a.docstring().0)?,
            })
        }),
        def("handoff", En, "a person {string}", NoArg, |a| {
            Ok(StepAction::Handoff {
                reason: handoff_reason(&a.text(0))?,
            })
        }),
        def("handoff", Es, "una persona {string}", NoArg, |a| {
            Ok(StepAction::Handoff {
                reason: handoff_reason(&a.text(0))?,
            })
        }),
        def("login", En, "I am logged in as {string}", NoArg, |a| {
            Ok(StepAction::Login {
                credential: a.text(0),
            })
        }),
        def(
            "login",
            Es,
            "que inicié sesión como {string}",
            NoArg,
            |a| {
                Ok(StepAction::Login {
                    credential: a.text(0),
                })
            },
        ),
        def(
            "fill.credential.username",
            En,
            "I fill {string} with the username of credential {string}",
            NoArg,
            |a| Ok(fill_credential(a, CredentialField::Username)),
        ),
        def(
            "fill.credential.username",
            Es,
            "completo el campo {string} con el usuario de la credencial {string}",
            NoArg,
            |a| Ok(fill_credential(a, CredentialField::Username)),
        ),
        def(
            "fill.credential.password",
            En,
            "I fill {string} with the password of credential {string}",
            NoArg,
            |a| Ok(fill_credential(a, CredentialField::Password)),
        ),
        def(
            "fill.credential.password",
            Es,
            "completo el campo {string} con la contraseña de la credencial {string}",
            NoArg,
            |a| Ok(fill_credential(a, CredentialField::Password)),
        ),
        def(
            "fill.credential.totp",
            En,
            "I fill {string} with the TOTP code of credential {string}",
            NoArg,
            |a| Ok(fill_credential(a, CredentialField::Totp)),
        ),
        def(
            "fill.credential.totp",
            Es,
            "completo el campo {string} con el código TOTP de la credencial {string}",
            NoArg,
            |a| Ok(fill_credential(a, CredentialField::Totp)),
        ),
        def("plan.run", En, "I run the plan:", DocString, |a| {
            let (content, media_type) = a.docstring();
            Ok(StepAction::RunPlan {
                params: args::plan_params(content, media_type)?,
            })
        }),
        def("plan.run", Es, "ejecuto el plan:", DocString, |a| {
            let (content, media_type) = a.docstring();
            Ok(StepAction::RunPlan {
                params: args::plan_params(content, media_type)?,
            })
        }),
    ]
}

/// Extra phrases of the overlap corpus: the documented legacy forms.
pub const EXTRA_PHRASES: [&str; 14] = [
    "I press \"Enter\"",
    "pulso \"Ctrl+A\"",
    "I press Ctrl+A",
    "I wait 200ms",
    "espero 500 ms",
    "espero 2 s",
    "pulso el botón \"Entrar\"",
    "I click the button \"Sign in\"",
    "I fill \"Password\" with secret \"PASSWORD\"",
    "completo el campo \"Password\" con el secreto \"PASSWORD\"",
    "I fill \"Email\" with \"a@b.test\"",
    "I see 'single quoted'",
    "I see the heading \"Welcome\"",
    "the checkbox \"Terms\" is checked",
];

/// A definition list compiled once: the built-in steps, then the aliases of `--steps`.
pub struct Registry {
    pub defs: Vec<StepDef>,
    compiled: Vec<Compiled>,
    /// `defs[..builtins]` are built-in steps; the rest are aliases.
    builtins: usize,
    pub aliases: Vec<Alias>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Registry({} steps, {} aliases)",
            self.builtins,
            self.aliases.len()
        )
    }
}

/// One phrase of the corpus that does not match exactly one definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlap {
    pub phrase: String,
    pub matches: Vec<String>,
    /// Indexes of the matching definitions.
    pub indexes: Vec<usize>,
}

/// A step that matched exactly one definition, with typed values.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub def: StepDef,
    pub action: StepAction,
    pub args: Vec<Arg>,
    pub captures: Vec<(String, Capture)>,
}

impl Registry {
    pub fn compile(defs: Vec<StepDef>) -> Result<Self, String> {
        let custom = params::custom_regexes();
        let compiled = defs
            .iter()
            .map(|def| expr::compile(def.expression, &custom))
            .collect::<Result<Vec<_>, _>>()?;
        let builtins = defs.len();
        Ok(Self {
            defs,
            compiled,
            builtins,
            aliases: Vec::new(),
        })
    }

    /// Spec 031 R1: the built-in registry plus `aliases`. Every alias sub-step must match
    /// exactly one built-in step (never an alias: one level) with the argument it declares,
    /// and the combined corpus must stay free of overlaps.
    pub fn with_aliases(aliases: Vec<Alias>) -> Result<Self, CommandError> {
        let mut registry = Self::compile(definitions())
            .map_err(|error| CommandError::new("GHERKIN_REGISTRY", error))?;
        let custom = params::custom_regexes();
        for (index, alias) in aliases.iter().enumerate() {
            let id: &'static str = Box::leak(alias.id.clone().into_boxed_str());
            let expression: &'static str = Box::leak(alias.expression.clone().into_boxed_str());
            registry.compiled.push(
                expr::compile(expression, &custom)
                    .map_err(|error| aliases::steps_error(&alias.source, error))?,
            );
            registry.defs.push(StepDef {
                id,
                lang: alias.lang,
                expression,
                argument: ArgKind::None,
                build: alias_build,
                alias: Some(index),
            });
        }
        registry.aliases = aliases;
        for alias in &registry.aliases {
            let (in_text, plain) = aliases::example_texts(&alias.expression, alias.lang);
            for (number, step) in alias.steps.iter().enumerate() {
                let (text, argument) = step.instantiate(&in_text, &plain);
                let context = |message: String| {
                    aliases::steps_error(
                        &alias.source,
                        format!("alias {:?} step {}: {message}", alias.id, number + 1),
                    )
                };
                if let Some(called) = registry
                    .matching(&text)
                    .into_iter()
                    .find(|index| *index >= registry.builtins)
                {
                    return Err(context(format!(
                        "calls the alias {:?}; an alias can only use built-in steps",
                        registry.defs[called].id
                    )));
                }
                let matches = registry.matching_builtins(&text);
                let [index] = matches.as_slice() else {
                    let code = if matches.is_empty() {
                        "UNKNOWN_STEP"
                    } else {
                        "AMBIGUOUS_STEP"
                    };
                    return Err(context(format!(
                        "{code}: {text:?} does not match exactly one step"
                    )));
                };
                check_argument(&registry.defs[*index], argument.as_ref())
                    .map_err(|error| context(format!("{}: {}", error.code, error.message)))?;
            }
        }
        if let Some(overlap) = registry.overlaps_with_aliases().into_iter().next() {
            let alias = overlap
                .indexes
                .iter()
                .find_map(|index| registry.defs[*index].alias)
                .map(|index| &registry.aliases[index]);
            let message = format!(
                "the phrase {:?} matches {} definitions: {}",
                overlap.phrase,
                overlap.matches.len(),
                overlap.matches.join(", ")
            );
            return Err(match alias {
                Some(alias) => aliases::steps_error(
                    &alias.source,
                    format!("alias {:?} overlaps: {message}", alias.id),
                ),
                None => CommandError::new("INVALID_STEPS_FILE", message),
            });
        }
        Ok(registry)
    }

    /// Spec 031 R1: overlaps of the built-in corpus plus one phrase per alias.
    pub fn overlaps_with_aliases(&self) -> Vec<Overlap> {
        self.overlaps(&EXTRA_PHRASES)
    }

    /// Indexes of the definitions whose expression matches the whole text.
    pub fn matching(&self, text: &str) -> Vec<usize> {
        let text = text.trim();
        self.compiled
            .iter()
            .enumerate()
            .filter(|(_, compiled)| compiled.captures(text).is_some())
            .map(|(index, _)| index)
            .collect()
    }

    /// Like [`Self::matching`], built-in steps only (alias sub-steps).
    fn matching_builtins(&self, text: &str) -> Vec<usize> {
        self.matching(text)
            .into_iter()
            .filter(|index| *index < self.builtins)
            .collect()
    }

    /// The canonical corpus: every expression with example values, plus `extra`.
    pub fn corpus(&self, extra: &[&str]) -> Vec<String> {
        let mut phrases: Vec<String> = self
            .defs
            .iter()
            .map(|def| instantiate(def.expression, def.lang))
            .collect();
        phrases.extend(extra.iter().map(|phrase| phrase.to_string()));
        phrases
    }

    /// Phrases of the corpus that match zero or several definitions.
    pub fn overlaps(&self, extra: &[&str]) -> Vec<Overlap> {
        self.corpus(extra)
            .into_iter()
            .filter_map(|phrase| {
                let matches = self.matching(&phrase);
                (matches.len() != 1).then(|| Overlap {
                    matches: matches
                        .iter()
                        .map(|index| format!("{:?}", self.defs[*index]))
                        .collect(),
                    indexes: matches,
                    phrase,
                })
            })
            .collect()
    }

    /// Resolve a step: exactly one definition, typed parameters, a declared argument.
    pub fn resolve(
        &self,
        text: &str,
        argument: Option<&StepArgument>,
    ) -> Result<Resolved, CommandError> {
        let text = text.trim();
        let matches = self.matching(text);
        let index = match matches.as_slice() {
            [] => {
                let suggestions = suggest::suggest(text, &self.defs, suggest::MAX_SUGGESTIONS);
                let hint = suggestions
                    .iter()
                    .map(|suggestion| format!("`{}` ({})", suggestion.template, suggestion.id))
                    .collect::<Vec<_>>()
                    .join(", ");
                let message = if hint.is_empty() {
                    "step does not match the runner registry".to_string()
                } else {
                    format!("step does not match the runner registry; closest: {hint}")
                };
                return Err(CommandError::new("UNKNOWN_STEP", message).with_details(json!({
                    "suggestions": suggestions.iter().map(suggest::Suggestion::to_json).collect::<Vec<_>>()
                })));
            }
            [index] => *index,
            several => {
                let ids: Vec<String> = several
                    .iter()
                    .map(|index| {
                        format!(
                            "{}/{}",
                            self.defs[*index].id,
                            self.defs[*index].lang.as_str()
                        )
                    })
                    .collect();
                return Err(CommandError::new(
                    "AMBIGUOUS_STEP",
                    format!(
                        "step matches {} registered patterns: {}",
                        ids.len(),
                        ids.join(", ")
                    ),
                )
                .with_details(json!({"definitions": ids})));
            }
        };
        let def = self.defs[index];
        let found = self.compiled[index]
            .captures(text)
            .expect("matching definition captures");
        let names = self.compiled[index].params().to_vec();
        let values = names
            .iter()
            .zip(&found)
            .map(|(name, capture)| params::convert(name, capture))
            .collect::<Result<Vec<_>, _>>()?;
        check_argument(&def, argument)?;
        let action = match def.alias {
            Some(index) => self.expand_alias(index, &names, &found)?,
            None => (def.build)(&Args {
                values: values.clone(),
                argument,
            })?,
        };
        Ok(Resolved {
            def,
            action,
            args: values,
            captures: names.into_iter().zip(found).collect(),
        })
    }

    /// Spec 031 R1: an alias step, its sub-steps filled with the captured texts and
    /// resolved against the built-in steps (typed values checked here, at resolve time).
    fn expand_alias(
        &self,
        index: usize,
        names: &[String],
        found: &[Capture],
    ) -> Result<StepAction, CommandError> {
        let alias = &self.aliases[index];
        let (in_text, plain): (Vec<String>, Vec<String>) = names
            .iter()
            .zip(found)
            .map(|(name, capture)| aliases::capture_texts(name, capture))
            .unzip();
        let mut steps = Vec::new();
        for (number, step) in alias.steps.iter().enumerate() {
            let (text, argument) = step.instantiate(&in_text, &plain);
            let matches = self.matching_builtins(&text);
            let context = |error: CommandError| {
                let message = format!(
                    "alias {:?} step {} ({text:?}): {}",
                    alias.id,
                    number + 1,
                    error.message
                );
                CommandError { message, ..error }
            };
            let [sub] = matches.as_slice() else {
                return Err(context(CommandError::new(
                    "UNKNOWN_STEP",
                    "the expanded step does not match exactly one built-in step",
                )));
            };
            let def = self.defs[*sub];
            let captures = self.compiled[*sub]
                .captures(text.trim())
                .expect("matching definition captures");
            let values = self.compiled[*sub]
                .params()
                .iter()
                .zip(&captures)
                .map(|(name, capture)| params::convert(name, capture))
                .collect::<Result<Vec<_>, _>>()
                .map_err(context)?;
            check_argument(&def, argument.as_ref()).map_err(context)?;
            let action = (def.build)(&Args {
                values,
                argument: argument.as_ref(),
            })
            .map_err(context)?;
            steps.push(AliasStep { text, action });
        }
        Ok(StepAction::Alias {
            id: alias.id.clone(),
            steps,
        })
    }

    /// `--list-steps`: the vocabulary and the parameter types, in registry order. Aliases
    /// (spec 031) carry `alias: true`, their source and their step templates.
    pub fn list(&self) -> Value {
        json!({
            "steps": self.defs.iter().zip(&self.compiled).map(|(def, compiled)| {
                let mut entry = json!({
                    "id": def.id,
                    "lang": def.lang.as_str(),
                    "expression": def.expression,
                    "params": compiled.params(),
                    "argument": def.argument.as_str(),
                });
                if let Some(index) = def.alias {
                    let alias = &self.aliases[index];
                    entry["alias"] = json!(true);
                    entry["source"] = json!(alias.source);
                    entry["steps"] = json!(alias.steps.iter().map(|step| step.text.as_str()).collect::<Vec<_>>());
                    if let Some(description) = &alias.description {
                        entry["description"] = json!(description);
                    }
                }
                entry
            }).collect::<Vec<_>>(),
            "parameterTypes": PARAM_TYPES.iter().map(|param| json!({
                "name": param.name,
                "regex": param.regex,
                "description": param.description,
            })).collect::<Vec<_>>(),
            "roles": params::known_roles().collect::<Vec<_>>(),
        })
    }
}

/// A step argument against what the definition declares.
fn check_argument(def: &StepDef, argument: Option<&StepArgument>) -> Result<(), CommandError> {
    match (def.argument, argument) {
        (ArgKind::None, Some(given)) => Err(CommandError::new(
            "UNEXPECTED_STEP_ARGUMENT",
            format!(
                "step {:?} takes no argument but has a {}",
                def.id,
                given.kind().as_str()
            ),
        )),
        (expected, Some(given)) if expected != given.kind() => Err(CommandError::new(
            "UNEXPECTED_STEP_ARGUMENT",
            format!(
                "step {:?} takes a {} but has a {}",
                def.id,
                expected.as_str(),
                given.kind().as_str()
            ),
        )),
        (ArgKind::Table | ArgKind::DocString, None) => Err(CommandError::new(
            "MISSING_STEP_ARGUMENT",
            format!("step {:?} needs a {}", def.id, def.argument.as_str()),
        )),
        _ => Ok(()),
    }
}

/// Spec 031 R1: the registry of a run: the built-in one, or built-in plus the aliases of
/// `--steps FILE` (compiled once per process and kept for its lifetime).
pub fn registry_for(steps: Option<&std::path::Path>) -> Result<&'static Registry, CommandError> {
    let Some(path) = steps else {
        return registry();
    };
    let shown = path.display().to_string();
    let text = std::fs::read_to_string(path)
        .map_err(|error| aliases::steps_error(&shown, format!("could not read: {error}")))?;
    let registry = Registry::with_aliases(aliases::parse_steps_file(&text, &shown)?)?;
    Ok(Box::leak(Box::new(registry)))
}

/// An expression with each parameter replaced by its example value.
pub fn instantiate(expression: &str, lang: Lang) -> String {
    let mut out = expression.to_string();
    for param in PARAM_TYPES {
        let example = match lang {
            Lang::En => param.example_en,
            Lang::Es => param.example_es,
        };
        out = out.replace(&format!("{{{}}}", param.name), example);
    }
    out
}

/// The process-wide registry (compiled and overlap-checked once).
pub fn registry() -> Result<&'static Registry, CommandError> {
    static REGISTRY: OnceLock<Result<Registry, String>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            let registry = Registry::compile(definitions())?;
            let overlaps = registry.overlaps(&EXTRA_PHRASES);
            if overlaps.is_empty() {
                Ok(registry)
            } else {
                Err(format!("step registry overlaps: {overlaps:?}"))
            }
        })
        .as_ref()
        .map_err(|error| CommandError::new("GHERKIN_REGISTRY", error.clone()))
}

/// Resolve a step text that has no argument (F32 compatibility).
pub fn parse_step(text: &str) -> Result<StepAction, CommandError> {
    registry()?
        .resolve(text, None)
        .map(|resolved| resolved.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h10_a_person_step_in_both_languages() {
        assert_eq!(
            parse_step("a person \"solves the CAPTCHA\"").unwrap(),
            StepAction::Handoff {
                reason: "solves the CAPTCHA".into()
            }
        );
        assert_eq!(
            parse_step("una persona \"resuelve el CAPTCHA\"").unwrap(),
            StepAction::Handoff {
                reason: "resuelve el CAPTCHA".into()
            }
        );
        let empty = parse_step("a person \"  \"").unwrap_err();
        assert_eq!(empty.code, "INVALID_STEP_PARAMETER");
    }

    #[test]
    fn c12_credential_steps_are_in_the_registry_in_both_languages() {
        assert_eq!(
            parse_step("I am logged in as \"staging-admin\"").unwrap(),
            StepAction::Login {
                credential: "staging-admin".into()
            }
        );
        assert_eq!(
            parse_step("que inicié sesión como \"staging-admin\"").unwrap(),
            StepAction::Login {
                credential: "staging-admin".into()
            }
        );
        for (text, value) in [
            (
                "I fill \"Email\" with the username of credential \"staging-admin\"",
                CredentialField::Username,
            ),
            (
                "completo el campo \"Contraseña\" con la contraseña de la credencial \"staging-admin\"",
                CredentialField::Password,
            ),
            (
                "I fill \"Code\" with the TOTP code of credential \"staging-admin\"",
                CredentialField::Totp,
            ),
            (
                "completo el campo \"Código\" con el código TOTP de la credencial \"staging-admin\"",
                CredentialField::Totp,
            ),
        ] {
            match parse_step(text).unwrap() {
                StepAction::FillCredential {
                    credential,
                    value: got,
                    ..
                } => {
                    assert_eq!(credential, "staging-admin");
                    assert_eq!(got, value, "{text}");
                }
                other => panic!("{text}: {other:?}"),
            }
        }
        // A plain value is still `fill`, never a credential.
        assert!(matches!(
            parse_step("I fill \"Email\" with \"credential\"").unwrap(),
            StepAction::Fill { .. }
        ));
        // Every promoted credential phrase is a registry phrase (spec 044-B promote).
        for (id, en, es) in nautaz_protocol::CASE_PHRASES {
            if id == "login" || id.starts_with("fill.credential.") {
                let defs: Vec<_> = definitions().into_iter().filter(|d| d.id == id).collect();
                assert!(defs.iter().any(|d| d.expression == en), "{id} en");
                assert!(defs.iter().any(|d| d.expression == es), "{id} es");
            }
        }
        let suggestions = suggest::suggest("I am loged in as \"staging-admin\"", &definitions(), 3);
        assert_eq!(suggestions[0].id, "login");
    }

    fn resolve(text: &str) -> Result<StepAction, CommandError> {
        parse_step(text)
    }

    #[test]
    fn s025_r1_legacy_phrases_resolve_to_same_actions() {
        let cases: Vec<(&str, StepAction)> = vec![
            (
                "a clean space of 1024 by 768",
                StepAction::CleanSpace {
                    width: 1024,
                    height: 768,
                },
            ),
            (
                "un espacio limpio de 800 por 600",
                StepAction::CleanSpace {
                    width: 800,
                    height: 600,
                },
            ),
            (
                "the fixture app at \"/login\"",
                StepAction::Fixture {
                    path: "/login".into(),
                },
            ),
            (
                "la aplicación de fixture en \"/form\"",
                StepAction::Fixture {
                    path: "/form".into(),
                },
            ),
            (
                "I navigate to \"/search\"",
                StepAction::Navigate {
                    url: "/search".into(),
                },
            ),
            (
                "navego a \"https://example.com\"",
                StepAction::Navigate {
                    url: "https://example.com".into(),
                },
            ),
            (
                "I fill \"Email\" with \"a@b.test\"",
                StepAction::Fill {
                    field: "Email".into(),
                    value: "a@b.test".into(),
                },
            ),
            (
                "completo el campo \"Email\" con \"<email>\"",
                StepAction::Fill {
                    field: "Email".into(),
                    value: "<email>".into(),
                },
            ),
            (
                "I fill \"Password\" with secret \"PASSWORD\"",
                StepAction::FillSecret {
                    field: "Password".into(),
                    secret: "PASSWORD".into(),
                },
            ),
            (
                "completo el campo \"Password\" con el secreto \"password\"",
                StepAction::FillSecret {
                    field: "Password".into(),
                    secret: "PASSWORD".into(),
                },
            ),
            (
                "I click the button \"Sign in\"",
                StepAction::ClickButton {
                    name: "Sign in".into(),
                },
            ),
            (
                "pulso el botón \"Entrar\"",
                StepAction::ClickButton {
                    name: "Entrar".into(),
                },
            ),
            (
                "I click \"Aceptar\"",
                StepAction::Click {
                    name: "Aceptar".into(),
                },
            ),
            (
                "hago clic en \"Aceptar\"",
                StepAction::Click {
                    name: "Aceptar".into(),
                },
            ),
            (
                "I type \"hola\"",
                StepAction::Type {
                    text: "hola".into(),
                },
            ),
            (
                "escribo \"say \\\"hi\\\"\"",
                StepAction::Type {
                    text: "say \"hi\"".into(),
                },
            ),
            (
                "I press Enter",
                StepAction::Press {
                    key: "Enter".into(),
                },
            ),
            (
                "I press \"Enter\"",
                StepAction::Press {
                    key: "Enter".into(),
                },
            ),
            (
                "pulso Ctrl+A",
                StepAction::Press {
                    key: "Ctrl+A".into(),
                },
            ),
            ("pulso \"Tab\"", StepAction::Press { key: "Tab".into() }),
            (
                "I see \"Welcome\"",
                StepAction::See {
                    text: "Welcome".into(),
                },
            ),
            (
                "aparece \"Bienvenido\"",
                StepAction::See {
                    text: "Bienvenido".into(),
                },
            ),
            (
                "the URL contains \"/welcome\"",
                StepAction::UrlContains {
                    text: "/welcome".into(),
                },
            ),
            (
                "la URL contiene \"/form\"",
                StepAction::UrlContains {
                    text: "/form".into(),
                },
            ),
            ("I wait 200 ms", StepAction::WaitMs { ms: 200 }),
            ("espero 500ms", StepAction::WaitMs { ms: 500 }),
            ("I capture evidence", StepAction::Capture),
            ("capturo evidencia", StepAction::Capture),
            (
                "there are no unexpected JavaScript errors",
                StepAction::NoConsoleErrors,
            ),
            (
                "no hay errores JavaScript no permitidos",
                StepAction::NoConsoleErrors,
            ),
            (
                "  I see \"padded\"  ",
                StepAction::See {
                    text: "padded".into(),
                },
            ),
        ];
        for (text, action) in cases {
            assert_eq!(resolve(text).unwrap(), action, "{text}");
        }
    }

    #[test]
    fn s025_r2_corpus_has_exactly_one_match_per_phrase() {
        let registry = registry().expect("registry compiles without overlaps");
        assert!(registry.overlaps(&EXTRA_PHRASES).is_empty());
        for def in &registry.defs {
            assert!(
                !def.expression.contains(['(', ')', '/']),
                "registry expressions are literals plus parameters: {def:?}"
            );
        }
        let ids: std::collections::BTreeSet<&str> =
            registry.defs.iter().map(|def| def.id).collect();
        for id in ids {
            let langs: std::collections::BTreeSet<Lang> = registry
                .defs
                .iter()
                .filter(|def| def.id == id)
                .map(|def| def.lang)
                .collect();
            assert_eq!(langs.len(), 2, "{id} has an EN and an ES phrase");
        }
    }

    #[test]
    fn s025_r2_overlap_detector_flags_a_conflicting_definition() {
        let mut defs = definitions();
        defs.push(def(
            "broad",
            Lang::En,
            "I {word} {string}",
            ArgKind::None,
            |_| Ok(StepAction::Capture),
        ));
        let registry = Registry::compile(defs).unwrap();
        let overlaps = registry.overlaps(&EXTRA_PHRASES);
        assert!(
            overlaps
                .iter()
                .any(|overlap| overlap.phrase == "I type \"Sample\"" && overlap.matches.len() == 2)
        );
    }

    #[test]
    fn s025_r3_typed_parameters_fail_with_their_reason() {
        for (text, code) in [
            ("I click the buton \"Entrar\"", "INVALID_STEP_PARAMETER"),
            ("I press Entr", "INVALID_STEP_PARAMETER"),
            ("I press the Enter key", "UNKNOWN_STEP"),
            ("espero 2 h", "INVALID_STEP_PARAMETER"),
            ("espero 61 s", "INVALID_STEP_PARAMETER"),
            ("a clean space of 10 by 10", "INVALID_STEP_PARAMETER"),
            ("the button \"Go\" is broken", "INVALID_STEP_PARAMETER"),
            (
                "I see -1 elements with role button",
                "INVALID_STEP_PARAMETER",
            ),
        ] {
            assert_eq!(resolve(text).unwrap_err().code, code, "{text}");
        }
    }

    #[test]
    fn s025_new_steps_resolve() {
        let cases: Vec<(&str, StepAction)> = vec![
            (
                "I select \"Madrid\" in \"Ciudad\"",
                StepAction::Select {
                    option: "Madrid".into(),
                    field: "Ciudad".into(),
                },
            ),
            (
                "marco \"Acepto\"",
                StepAction::Check {
                    name: "Acepto".into(),
                },
            ),
            (
                "I uncheck \"News\"",
                StepAction::Uncheck {
                    name: "News".into(),
                },
            ),
            (
                "paso el ratón por \"Menú\"",
                StepAction::Hover {
                    name: "Menú".into(),
                },
            ),
            (
                "I drag \"A\" to \"B\"",
                StepAction::Drag {
                    from: "A".into(),
                    to: "B".into(),
                },
            ),
            (
                "adjunto \"cv.pdf\" en \"Archivo\"",
                StepAction::Upload {
                    file: "cv.pdf".into(),
                    field: "Archivo".into(),
                },
            ),
            (
                "I wait for the button \"Later\"",
                StepAction::WaitElement {
                    role: "button".into(),
                    name: "Later".into(),
                },
            ),
            (
                "veo el heading \"Hola\"",
                StepAction::ExpectVisible {
                    role: "heading".into(),
                    name: "Hola".into(),
                },
            ),
            (
                "I do not see \"Error\"",
                StepAction::NotSee {
                    text: "Error".into(),
                },
            ),
            (
                "el checkbox \"Acepto\" está marcado",
                StepAction::ExpectState {
                    role: "checkbox".into(),
                    name: "Acepto".into(),
                    state: ElementState::Checked,
                },
            ),
            (
                "the field \"Email\" has value \"a@b\"",
                StepAction::ExpectValue {
                    field: "Email".into(),
                    value: "a@b".into(),
                },
            ),
            (
                "veo 3 elementos con rol row",
                StepAction::ExpectCount {
                    count: 3,
                    role: "row".into(),
                },
            ),
            (
                "the URL is \"http://x/\"",
                StepAction::UrlIs {
                    url: "http://x/".into(),
                },
            ),
            (
                "el título es \"Inicio\"",
                StepAction::TitleIs {
                    title: "Inicio".into(),
                },
            ),
            (
                "pulso el link \"Ayuda\"",
                StepAction::ClickRole {
                    role: "link".into(),
                    name: "Ayuda".into(),
                },
            ),
        ];
        for (text, action) in cases {
            assert_eq!(resolve(text).unwrap(), action, "{text}");
        }
    }

    #[test]
    fn s025_r5_unexpected_and_missing_step_arguments() {
        let registry = registry().unwrap();
        let table = StepArgument::Table(vec![vec!["Email".into(), "a".into()]]);
        let doc = StepArgument::DocString {
            content: "hola".into(),
            media_type: None,
        };
        assert_eq!(
            registry
                .resolve("I see \"x\"", Some(&table))
                .unwrap_err()
                .code,
            "UNEXPECTED_STEP_ARGUMENT"
        );
        assert_eq!(
            registry
                .resolve("I see \"x\"", Some(&doc))
                .unwrap_err()
                .code,
            "UNEXPECTED_STEP_ARGUMENT"
        );
        assert_eq!(
            registry.resolve("I fill the form:", None).unwrap_err().code,
            "MISSING_STEP_ARGUMENT"
        );
        assert_eq!(
            registry
                .resolve("I fill the form:", Some(&doc))
                .unwrap_err()
                .code,
            "UNEXPECTED_STEP_ARGUMENT"
        );
        assert_eq!(
            registry.resolve("escribo:", Some(&table)).unwrap_err().code,
            "UNEXPECTED_STEP_ARGUMENT"
        );
        let resolved = registry
            .resolve("completo el formulario:", Some(&table))
            .unwrap();
        assert_eq!(resolved.def.id, "form.fill");
        assert!(matches!(resolved.action, StepAction::FormFill { ref rows } if rows.len() == 1));
        let typed = registry.resolve("I type:", Some(&doc)).unwrap();
        assert_eq!(
            typed.action,
            StepAction::TypeDoc {
                text: "hola".into()
            }
        );
    }

    #[test]
    fn s025_r8_list_steps_shape_and_order() {
        let list = registry().unwrap().list();
        let steps = list["steps"].as_array().unwrap();
        assert_eq!(steps.len(), definitions().len());
        assert_eq!(
            steps[0],
            json!({"id":"space.clean","lang":"en","expression":"a clean space of {int} by {int}",
                   "params":["int","int"],"argument":"none"})
        );
        let form = steps.iter().find(|step| step["id"] == "form.fill").unwrap();
        assert_eq!(form["argument"], "dataTable");
        let plan = steps.iter().find(|step| step["id"] == "plan.run").unwrap();
        assert_eq!(plan["argument"], "docString");
        assert_eq!(list, registry().unwrap().list(), "stable");
        assert!(
            list["parameterTypes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "duration")
        );
        assert!(
            list["roles"]
                .as_array()
                .unwrap()
                .iter()
                .any(|role| role == "checkbox")
        );
    }

    #[test]
    fn s025_r10_unknown_step_carries_suggestions() {
        let error = resolve("I clik the button \"Entrar\"").unwrap_err();
        assert_eq!(error.code, "UNKNOWN_STEP");
        assert!(
            error.message.contains("I click the button \"Entrar\""),
            "{}",
            error.message
        );
        let suggestions = error.details.unwrap()["suggestions"].clone();
        assert_eq!(suggestions.as_array().unwrap().len(), 3);
        assert_eq!(suggestions[0]["id"], "click.role");
    }
}
