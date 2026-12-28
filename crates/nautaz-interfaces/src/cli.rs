//! Native CLI argument parsing and execution (F16).

use nautaz_protocol::{CommandError, EngineName, RequiredEngine};
use nautaz_runtime::ServeOptions;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::client::invalid;
pub(crate) use crate::client::validate_params;
pub use crate::client::{
    build_request, daemon_call, default_socket_path, effective_connect_timeout,
    resolve_socket_path, set_connect_timeout,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Serve(ServeOptions),
    Cli(CliOptions),
    Mcp(McpOptions),
    Gherkin(Box<GherkinOptions>),
    /// F47: `artifacts usage|prune` (offline, opt-in retention).
    Artifacts(crate::artifacts::ArtifactsOptions),
    /// Spec 042: `connect list|<client>` (guided MCP setup).
    Connect(crate::connect::ConnectOptions),
    /// Spec 042: `doctor` (staged diagnosis).
    Doctor(crate::doctor::DoctorOptions),
    /// Legacy `--service` stdin mode or desktop mode.
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOptions {
    pub socket: PathBuf,
    pub method: String,
    pub params: Option<String>,
    /// `--connect-timeout <secs>`; `None` = `NAUTAZ_CONNECT_TIMEOUT` or 10 s.
    pub connect_timeout: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpOptions {
    pub socket: PathBuf,
    pub connect_timeout: Option<Duration>,
}

/// Spec 025: what `nautaz gherkin` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GherkinMode {
    /// Run the feature through the daemon.
    Run,
    /// `--dry-run`: resolve every step without the daemon.
    DryRun,
    /// `--list-steps`: print the vocabulary (no feature, no daemon).
    ListSteps,
    /// `suggest "TEXT"`: closest definitions for a step text.
    Suggest(String),
    /// Spec 044-B: `promote TIMELINE`: evidence to a `.feature` + typed plan (no daemon).
    Promote(Box<PromoteArgs>),
}

/// Spec 044-B (E03): `nautaz gherkin promote <timeline.json|bundle dir> [--until SEQ |
/// --finding ID] [--locale en|es] [--name TEXT] [--base-url URL] [--out-dir DIR]
/// [--format gherkin|playwright|all]` (spec 050: `playwright` writes a `.spec.ts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromoteArgs {
    pub timeline: PathBuf,
    pub until: Option<u64>,
    pub finding: Option<String>,
    /// `en` (default) or `es`.
    pub locale: String,
    pub name: Option<String>,
    pub base_url: Option<String>,
    /// Write `case.feature` and `case.plan.json` there; without it, print them.
    pub out_dir: Option<PathBuf>,
    /// Spec 050: what to write (default `gherkin`: the feature and the plan).
    pub format: PromoteFormat,
}

/// Spec 050: output of `gherkin promote --format`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PromoteFormat {
    /// `case.feature` + `case.plan.json` (spec 044-B).
    #[default]
    Gherkin,
    /// `<name>.spec.ts` for `@playwright/test`.
    Playwright,
    /// Both.
    All,
}

impl PromoteFormat {
    pub fn gherkin(self) -> bool {
        matches!(self, Self::Gherkin | Self::All)
    }
    pub fn playwright(self) -> bool {
        matches!(self, Self::Playwright | Self::All)
    }
}

/// Spec 044-B: `--retries` bound (re-runs of a failed scenario).
pub const MAX_GHERKIN_RETRIES: u32 = 3;

fn parse_promote(args: &[String]) -> Result<PromoteArgs, CommandError> {
    let mut parsed = PromoteArgs {
        timeline: PathBuf::new(),
        until: None,
        finding: None,
        locale: "en".into(),
        name: None,
        base_url: None,
        out_dir: None,
        format: PromoteFormat::Gherkin,
    };
    let mut timeline = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = || -> Result<String, CommandError> {
            if let Some(value) = inline.clone() {
                return Ok(value);
            }
            index += 1;
            args.get(index)
                .cloned()
                .ok_or_else(|| invalid(format!("{name} requires a value")))
        };
        match name {
            "--until" => {
                let raw = value()?;
                parsed.until =
                    Some(raw.parse().map_err(|_| {
                        invalid(format!("--until takes a step number; got {raw:?}"))
                    })?);
            }
            "--finding" => parsed.finding = Some(value()?),
            "--locale" => {
                let locale = value()?;
                if !matches!(locale.as_str(), "en" | "es") {
                    return Err(invalid(format!(
                        "--locale must be en or es; got {locale:?}"
                    )));
                }
                parsed.locale = locale;
            }
            "--name" => parsed.name = Some(value()?),
            "--base-url" => parsed.base_url = Some(value()?),
            "--out-dir" => parsed.out_dir = Some(PathBuf::from(value()?)),
            "--format" => {
                let format = value()?;
                parsed.format = match format.as_str() {
                    "gherkin" => PromoteFormat::Gherkin,
                    "playwright" => PromoteFormat::Playwright,
                    "all" => PromoteFormat::All,
                    _ => {
                        return Err(invalid(format!(
                            "--format must be gherkin, playwright or all; got {format:?}"
                        )));
                    }
                };
            }
            other if other.starts_with('-') => {
                return Err(invalid(format!("unknown gherkin promote option {other:?}")));
            }
            _ if timeline.is_some() => {
                return Err(invalid("gherkin promote takes exactly one timeline"));
            }
            _ => timeline = Some(PathBuf::from(arg)),
        }
        index += 1;
    }
    if parsed.until.is_some() && parsed.finding.is_some() {
        return Err(invalid("--until and --finding are exclusive"));
    }
    parsed.timeline = timeline.ok_or_else(|| {
        invalid("gherkin promote requires an evidence timeline.json (or its folder)")
    })?;
    Ok(parsed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GherkinOptions {
    pub mode: GherkinMode,
    pub socket: PathBuf,
    /// Empty for `--list-steps` and `suggest`.
    pub feature: PathBuf,
    pub base_url: Option<String>,
    pub secrets: Vec<String>,
    pub allow_console_errors: Vec<String>,
    pub tags: Vec<String>,
    pub json_report: Option<PathBuf>,
    pub junit_report: Option<PathBuf>,
    /// `--messages FILE`: Cucumber Messages NDJSON.
    pub messages: Option<PathBuf>,
    pub connect_timeout: Option<Duration>,
    /// Spec 031 R1: `--steps FILE`, declarative step aliases.
    pub steps: Option<PathBuf>,
    /// Spec 031 R3: `--step-timeout MS` (1000..=60000, default 5000).
    pub step_timeout_ms: u64,
    /// Spec 044-B: `--ctrf FILE`, CTRF 0.3.0 results of the run.
    pub ctrf_report: Option<PathBuf>,
    /// Spec 044-B: `--retries N` (0..=3): re-run a scenario that failed an assertion or
    /// timed out; a later pass marks it flaky and keeps the failed attempts.
    pub retries: u32,
    /// Spec 044-B: `--evidence`: record each scenario's space and export its portable
    /// report (`evidence export`) into the daemon's evidence folder.
    pub evidence: bool,
    /// Spec 044-B: `--report-locale en|es` of those reports.
    pub report_locale: Option<String>,
    /// Spec 044-C: `--project FILE`, a `nautaz.project/v1` profile (no feature file).
    pub project: Option<PathBuf>,
    /// Spec 044-C: viewport of a project cell (over the feature's own size).
    pub viewport: Option<(u32, u32)>,
    /// Spec 044-C: `--artifacts-dir DIR`, over the profile's `artifactsDir` (a CI's output).
    pub artifacts_dir: Option<PathBuf>,
    /// Spec 052 (C12): `--allow-credentials`: the run's spaces get `policy credentials:
    /// "allow"`, so its `login`/credential steps may use the user's vault.
    pub allow_credentials: bool,
    /// Spec 053 (H10): `--ci`: no person is there, so a «a person …» step fails at once
    /// (`HANDOFF_NO_PERSON`, class `infrastructure`) instead of waiting.
    pub ci: bool,
    /// Spec 056 (M03): `--engine NAME`, the engine of the run's spaces. With `--project`, over
    /// the profile's `engines`.
    pub engine: Option<EngineName>,
}

fn parse_retries(raw: &str) -> Result<u32, CommandError> {
    raw.parse::<u32>()
        .ok()
        .filter(|n| *n <= MAX_GHERKIN_RETRIES)
        .ok_or_else(|| {
            invalid(format!(
                "--retries must be 0..={MAX_GHERKIN_RETRIES}; got {raw:?}"
            ))
        })
}

fn parse_report_locale(raw: &str) -> Result<String, CommandError> {
    match raw {
        "en" | "es" => Ok(raw.to_string()),
        other => Err(invalid(format!(
            "--report-locale must be en or es; got {other:?}"
        ))),
    }
}

/// `--connect-timeout <secs>` / `--connect-timeout=<secs>` at `args[index]`: returns the
/// parsed value and how many arguments it consumed.
fn connect_timeout_arg(
    args: &[String],
    index: usize,
) -> Result<Option<(Duration, usize)>, CommandError> {
    let arg = &args[index];
    let (value, used) = if arg == "--connect-timeout" {
        let value = args
            .get(index + 1)
            .ok_or_else(|| invalid("--connect-timeout requires seconds"))?;
        (value.as_str(), 2)
    } else if let Some(value) = arg.strip_prefix("--connect-timeout=") {
        (value, 1)
    } else {
        return Ok(None);
    };
    nautaz_runtime::transport::retry::parse_connect_timeout(value)
        .map(|duration| Some((duration, used)))
        .map_err(invalid)
}

/// Spec 057 (N05): `--require-engine[=NAME]` or `--require-engine [NAME]`. `serve` takes
/// no positional argument, so a next argument that is not a flag can only be the name.
/// Returns the requirement and how many arguments it consumed.
fn require_engine_arg(
    inline: Option<&str>,
    next: Option<&String>,
) -> Result<(RequiredEngine, usize), CommandError> {
    let (name, used) = match (inline, next) {
        (Some(name), _) => (name, 1),
        (None, Some(next)) if !next.starts_with('-') => (next.as_str(), 2),
        (None, _) => return Ok((RequiredEngine::Any, 1)),
    };
    EngineName::parse(name)
        .map(|engine| (RequiredEngine::Named(engine), used))
        .ok_or_else(|| {
            invalid(format!(
                "--require-engine must be one of {} (or have no name, for any engine); got {name:?}",
                EngineName::ALL.map(EngineName::as_str).join(", ")
            ))
        })
}

/// Parse top-level arguments. Unknown legacy arguments are left for the existing native
/// parser; only `serve` and `cli` are consumed here.
pub fn parse_invocation(
    args: &[String],
    xdg_runtime: Option<&Path>,
    user: Option<&str>,
) -> Result<Invocation, CommandError> {
    match args.first().map(String::as_str) {
        Some("serve") => {
            let mut socket = None;
            let mut profile = None;
            let mut downloads_dir = None;
            let mut uploads_dir = None;
            let mut headless = false;
            let mut allow_evaluate = false;
            let mut allow_evaluate_main_world = false;
            let mut cookie_source = None;
            let mut artifact_dirs = Vec::new();
            let mut require_engine = None;
            let mut engine = None;
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if arg == "--headless" {
                    headless = true;
                    index += 1;
                    continue;
                }
                if arg == nautaz_protocol::ALLOW_EVALUATE_FLAG {
                    allow_evaluate = true;
                    index += 1;
                    continue;
                }
                if arg == nautaz_protocol::ALLOW_EVALUATE_MAIN_WORLD_FLAG {
                    allow_evaluate_main_world = true;
                    index += 1;
                    continue;
                }
                let (name, inline) = match arg.split_once('=') {
                    Some((name, value)) => (name, Some(value.to_string())),
                    None => (arg.as_str(), None),
                };
                if name == "--require-engine" {
                    let (required, used) =
                        require_engine_arg(inline.as_deref(), args.get(index + 1))?;
                    require_engine = Some(required);
                    index += used;
                    continue;
                }
                if name == "--engine" {
                    let value = inline.as_ref().or(args.get(index + 1));
                    let value = value.ok_or_else(|| invalid("--engine requires a name"))?;
                    engine = Some(nautaz_protocol::parse_engine(value)?);
                    index += if inline.is_some() { 1 } else { 2 };
                    continue;
                }
                let slot = match name {
                    "--socket" => &mut socket,
                    "--profile" => &mut profile,
                    "--downloads-dir" => &mut downloads_dir,
                    "--uploads-dir" => &mut uploads_dir,
                    "--cookie-source" => &mut cookie_source,
                    other => match nautaz_protocol::ArtifactKind::ALL
                        .into_iter()
                        .find(|kind| kind.flag() == other)
                    {
                        // Spec 019: per-kind output folders.
                        Some(kind) => {
                            let value = match inline {
                                Some(value) => {
                                    index += 1;
                                    value
                                }
                                None => {
                                    let value = args.get(index + 1).ok_or_else(|| {
                                        invalid(format!("{arg} requires a directory"))
                                    })?;
                                    index += 2;
                                    value.clone()
                                }
                            };
                            if value.is_empty() {
                                return Err(invalid(format!("{arg} requires a directory")));
                            }
                            artifact_dirs.push((kind, PathBuf::from(value)));
                            continue;
                        }
                        None => return Err(invalid(format!("unknown serve option {arg:?}"))),
                    },
                };
                let value = match inline {
                    Some(value) => {
                        index += 1;
                        value
                    }
                    None => {
                        let value = args
                            .get(index + 1)
                            .ok_or_else(|| invalid(format!("{arg} requires a value")))?;
                        index += 2;
                        value.clone()
                    }
                };
                *slot = Some(PathBuf::from(value));
            }
            if allow_evaluate_main_world && !allow_evaluate {
                return Err(invalid(format!(
                    "{} needs {} on the same command line",
                    nautaz_protocol::ALLOW_EVALUATE_MAIN_WORLD_FLAG,
                    nautaz_protocol::ALLOW_EVALUATE_FLAG
                )));
            }
            let socket = resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
            Ok(Invocation::Serve(ServeOptions {
                socket,
                profile,
                downloads_dir,
                uploads_dir,
                headless,
                allow_evaluate,
                allow_evaluate_main_world,
                cookie_source: cookie_source.map(|value: PathBuf| value.display().to_string()),
                artifact_dirs,
                require_engine,
                engine,
            }))
        }
        Some("mcp") => {
            let mut socket = None;
            let mut connect_timeout = None;
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if let Some((value, used)) = connect_timeout_arg(args, index)? {
                    connect_timeout = Some(value);
                    index += used;
                    continue;
                }
                if arg == "--socket" {
                    socket = Some(PathBuf::from(
                        args.get(index + 1)
                            .ok_or_else(|| invalid("--socket requires a value"))?,
                    ));
                    index += 2;
                    continue;
                }
                if let Some(value) = arg.strip_prefix("--socket=") {
                    socket = Some(PathBuf::from(value));
                } else {
                    return Err(invalid(format!("unknown mcp option {arg:?}")));
                }
                index += 1;
            }
            let socket = resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
            Ok(Invocation::Mcp(McpOptions {
                socket,
                connect_timeout,
            }))
        }
        Some("gherkin") if args.get(1).map(String::as_str) == Some("promote") => {
            Ok(Invocation::Gherkin(Box::new(GherkinOptions {
                mode: GherkinMode::Promote(Box::new(parse_promote(&args[2..])?)),
                socket: PathBuf::new(),
                feature: PathBuf::new(),
                base_url: None,
                secrets: Vec::new(),
                allow_console_errors: Vec::new(),
                tags: Vec::new(),
                json_report: None,
                junit_report: None,
                messages: None,
                connect_timeout: None,
                steps: None,
                step_timeout_ms: crate::gherkin::params::DEFAULT_STEP_TIMEOUT_MS,
                ctrf_report: None,
                retries: 0,
                evidence: false,
                report_locale: None,
                project: None,
                viewport: None,
                artifacts_dir: None,
                allow_credentials: false,
                ci: false,
                engine: None,
            })))
        }
        Some("gherkin") if args.get(1).map(String::as_str) == Some("suggest") => {
            let mut steps = None;
            let mut rest = Vec::new();
            let mut index = 2;
            while index < args.len() {
                let arg = &args[index];
                if arg == "--steps" {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| invalid("--steps requires a value"))?;
                    steps = Some(PathBuf::from(value));
                    index += 2;
                    continue;
                }
                if let Some(value) = arg.strip_prefix("--steps=") {
                    steps = Some(PathBuf::from(value));
                } else {
                    rest.push(arg.clone());
                }
                index += 1;
            }
            let text = match rest.as_slice() {
                [text] => text.clone(),
                _ => return Err(invalid("gherkin suggest takes exactly one step text")),
            };
            Ok(Invocation::Gherkin(Box::new(GherkinOptions {
                mode: GherkinMode::Suggest(text),
                socket: PathBuf::new(),
                feature: PathBuf::new(),
                base_url: None,
                secrets: Vec::new(),
                allow_console_errors: Vec::new(),
                tags: Vec::new(),
                json_report: None,
                junit_report: None,
                messages: None,
                connect_timeout: None,
                steps,
                step_timeout_ms: crate::gherkin::params::DEFAULT_STEP_TIMEOUT_MS,
                ctrf_report: None,
                retries: 0,
                evidence: false,
                report_locale: None,
                project: None,
                viewport: None,
                artifacts_dir: None,
                allow_credentials: false,
                ci: false,
                engine: None,
            })))
        }
        Some("gherkin") => {
            let mut mode = GherkinMode::Run;
            let mut messages = None;
            let mut socket = None;
            let mut feature = None;
            let mut base_url = None;
            let mut secrets = Vec::new();
            let mut allow_console_errors = Vec::new();
            let mut tags = Vec::new();
            let mut json_report = None;
            let mut junit_report = None;
            let mut connect_timeout = None;
            let mut steps = None;
            let mut step_timeout_ms = crate::gherkin::params::DEFAULT_STEP_TIMEOUT_MS;
            let mut ctrf_report = None;
            let mut retries = 0;
            let mut evidence = false;
            let mut report_locale = None;
            let mut project = None;
            let mut artifacts_dir = None;
            let mut allow_credentials = false;
            let mut engine = None;
            let mut ci = false;
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if let Some((value, used)) = connect_timeout_arg(args, index)? {
                    connect_timeout = Some(value);
                    index += used;
                    continue;
                }
                let take_value = |name: &str| -> Result<String, CommandError> {
                    args.get(index + 1)
                        .cloned()
                        .ok_or_else(|| invalid(format!("{name} requires a value")))
                };
                if arg == "--socket" {
                    socket = Some(PathBuf::from(take_value("--socket")?));
                    index += 2;
                    continue;
                }
                if arg == "--base-url" {
                    base_url = Some(take_value("--base-url")?);
                    index += 2;
                    continue;
                }
                if arg == "--secret" {
                    secrets.push(take_value("--secret")?);
                    index += 2;
                    continue;
                }
                if arg == "--allow-console-error" {
                    allow_console_errors.push(take_value("--allow-console-error")?);
                    index += 2;
                    continue;
                }
                if arg == "--tags" {
                    tags.push(take_value("--tags")?);
                    index += 2;
                    continue;
                }
                if arg == "--json-report" {
                    json_report = Some(PathBuf::from(take_value("--json-report")?));
                    index += 2;
                    continue;
                }
                if arg == "--junit" {
                    junit_report = Some(PathBuf::from(take_value("--junit")?));
                    index += 2;
                    continue;
                }
                if arg == "--messages" {
                    messages = Some(PathBuf::from(take_value("--messages")?));
                    index += 2;
                    continue;
                }
                if arg == "--steps" {
                    steps = Some(PathBuf::from(take_value("--steps")?));
                    index += 2;
                    continue;
                }
                if arg == "--ctrf" {
                    ctrf_report = Some(PathBuf::from(take_value("--ctrf")?));
                    index += 2;
                    continue;
                }
                if arg == "--retries" {
                    retries = parse_retries(&take_value("--retries")?)?;
                    index += 2;
                    continue;
                }
                if arg == "--evidence" {
                    evidence = true;
                    index += 1;
                    continue;
                }
                if arg == "--allow-credentials" {
                    allow_credentials = true;
                    index += 1;
                    continue;
                }
                if arg == "--ci" {
                    ci = true;
                    index += 1;
                    continue;
                }
                if arg == "--engine" {
                    engine = Some(nautaz_protocol::parse_engine(&take_value("--engine")?)?);
                    index += 2;
                    continue;
                }
                if arg == "--artifacts-dir" {
                    artifacts_dir = Some(PathBuf::from(take_value("--artifacts-dir")?));
                    index += 2;
                    continue;
                }
                if arg == "--project" {
                    project = Some(PathBuf::from(take_value("--project")?));
                    index += 2;
                    continue;
                }
                if arg == "--report-locale" {
                    report_locale = Some(parse_report_locale(&take_value("--report-locale")?)?);
                    index += 2;
                    continue;
                }
                if arg == "--step-timeout" {
                    step_timeout_ms =
                        crate::gherkin::params::parse_step_timeout(&take_value("--step-timeout")?)?;
                    index += 2;
                    continue;
                }
                if arg == "--dry-run" || arg == "--list-steps" {
                    let wanted = if arg == "--dry-run" {
                        GherkinMode::DryRun
                    } else {
                        GherkinMode::ListSteps
                    };
                    if mode != GherkinMode::Run && mode != wanted {
                        return Err(invalid("--dry-run and --list-steps are exclusive"));
                    }
                    mode = wanted;
                    index += 1;
                    continue;
                }
                if let Some(value) = arg.strip_prefix("--socket=") {
                    socket = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--base-url=") {
                    base_url = Some(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--secret=") {
                    secrets.push(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--allow-console-error=") {
                    allow_console_errors.push(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--tags=") {
                    tags.push(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--json-report=") {
                    json_report = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--junit=") {
                    junit_report = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--messages=") {
                    messages = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--steps=") {
                    steps = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--ctrf=") {
                    ctrf_report = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--retries=") {
                    retries = parse_retries(value)?;
                } else if let Some(value) = arg.strip_prefix("--artifacts-dir=") {
                    artifacts_dir = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--project=") {
                    project = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--report-locale=") {
                    report_locale = Some(parse_report_locale(value)?);
                } else if let Some(value) = arg.strip_prefix("--step-timeout=") {
                    step_timeout_ms = crate::gherkin::params::parse_step_timeout(value)?;
                } else if arg.starts_with('-') {
                    return Err(invalid(format!("unknown gherkin option {arg:?}")));
                } else if feature.is_some() {
                    return Err(invalid("gherkin accepts exactly one feature file"));
                } else {
                    feature = Some(PathBuf::from(arg));
                }
                index += 1;
            }
            if mode != GherkinMode::Run
                && (messages.is_some()
                    || json_report.is_some()
                    || junit_report.is_some()
                    || ctrf_report.is_some()
                    || retries > 0
                    || evidence)
            {
                return Err(invalid(
                    "--messages, --json-report, --junit, --ctrf, --retries and --evidence need a run (not --dry-run/--list-steps)",
                ));
            }
            if engine.is_some() && mode != GherkinMode::Run {
                return Err(invalid("--engine needs a run"));
            }
            if report_locale.is_some() && !evidence {
                return Err(invalid("--report-locale needs --evidence"));
            }
            if artifacts_dir.is_some() && project.is_none() {
                return Err(invalid("--artifacts-dir needs --project"));
            }
            if project.is_some() {
                // The profile carries the run's settings: only the socket, secrets, extra
                // tags and a base URL override (a CI's staging URL) come from the flags.
                if mode == GherkinMode::ListSteps
                    || feature.is_some()
                    || messages.is_some()
                    || json_report.is_some()
                    || junit_report.is_some()
                    || ctrf_report.is_some()
                    || retries > 0
                    || evidence
                    || report_locale.is_some()
                    || steps.is_some()
                {
                    return Err(invalid(
                        "--project takes no feature file and no --list-steps/--messages/--json-report/--junit/--ctrf/--retries/--evidence/--report-locale/--steps: set them in the profile",
                    ));
                }
                feature = Some(PathBuf::new());
            }
            if mode == GherkinMode::ListSteps {
                if feature.is_some() {
                    return Err(invalid("--list-steps takes no feature file"));
                }
                feature = Some(PathBuf::new());
            }
            let Some(feature) = feature else {
                return Err(invalid("gherkin requires a feature file"));
            };
            // Only a run talks to the daemon: --dry-run/--list-steps never need a socket.
            let socket = if mode == GherkinMode::Run {
                resolve_socket_path(socket.as_deref(), xdg_runtime, user)?
            } else {
                socket.unwrap_or_default()
            };
            Ok(Invocation::Gherkin(Box::new(GherkinOptions {
                mode,
                messages,
                socket,
                feature,
                base_url,
                secrets,
                allow_console_errors,
                tags,
                json_report,
                junit_report,
                connect_timeout,
                steps,
                step_timeout_ms,
                ctrf_report,
                retries,
                evidence,
                report_locale,
                project,
                viewport: None,
                artifacts_dir,
                allow_credentials,
                ci,
                engine,
            })))
        }
        Some("artifacts") => crate::artifacts::parse(&args[1..]).map(Invocation::Artifacts),
        Some("connect") => {
            crate::connect::parse(&args[1..], xdg_runtime, user).map(Invocation::Connect)
        }
        Some("doctor") => {
            crate::doctor::parse(&args[1..], xdg_runtime, user).map(Invocation::Doctor)
        }
        Some("cli") => {
            let mut socket = None;
            let mut connect_timeout = None;
            let mut positionals = Vec::new();
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if let Some((value, used)) = connect_timeout_arg(args, index)? {
                    connect_timeout = Some(value);
                    index += used;
                    continue;
                }
                if arg == "--socket" {
                    socket = Some(PathBuf::from(
                        args.get(index + 1)
                            .ok_or_else(|| invalid("--socket requires a value"))?,
                    ));
                    index += 2;
                    continue;
                }
                if let Some(value) = arg.strip_prefix("--socket=") {
                    socket = Some(PathBuf::from(value));
                } else if arg.starts_with('-') {
                    return Err(invalid(format!("unknown cli option {arg:?}")));
                } else {
                    positionals.push(arg.clone());
                }
                index += 1;
            }
            let Some(method) = positionals.first() else {
                return Err(invalid("cli requires a method"));
            };
            if positionals.len() > 2 {
                return Err(invalid("cli accepts method and optional params-json only"));
            }
            let params = positionals.get(1).cloned();
            if let Some(params) = params.as_deref() {
                validate_params(params)?;
            }
            let socket = resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
            Ok(Invocation::Cli(CliOptions {
                socket,
                method: method.clone(),
                params,
                connect_timeout,
            }))
        }
        _ => Ok(Invocation::Native),
    }
}

/// Spec 009: `NAUTAZ_NO_SOCKET=1` keeps the desktop window stdin-only.
pub const ENV_NO_SOCKET: &str = "NAUTAZ_NO_SOCKET";

/// Whether the desktop window also serves the daemon socket (spec 009).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowSocket {
    /// Bind this endpoint (same resolution as `serve`).
    Bind(PathBuf),
    /// Stdin only; `reason` says why (opt-out flag/env or `--service`).
    Off { reason: &'static str },
}

/// Socket of the desktop window from the native (no subcommand) arguments.
/// `--no-socket` > `--socket <path>` > `NAUTAZ_NO_SOCKET` > default endpoint.
pub fn parse_window_socket(
    args: &[String],
    no_socket_env: Option<&str>,
    xdg_runtime: Option<&Path>,
    user: Option<&str>,
) -> Result<WindowSocket, CommandError> {
    let mut explicit = None;
    let mut no_socket = false;
    let mut service = false;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--no-socket" {
            no_socket = true;
        } else if arg == "--service" {
            service = true;
        } else if arg == "--socket" {
            let value = args
                .get(index + 1)
                .filter(|value| !value.is_empty() && !value.starts_with("--"))
                .ok_or_else(|| invalid("--socket requires a path"))?;
            explicit = Some(PathBuf::from(value));
            index += 1;
        } else if let Some(value) = arg.strip_prefix("--socket=") {
            if value.is_empty() {
                return Err(invalid("--socket requires a path"));
            }
            explicit = Some(PathBuf::from(value));
        }
        index += 1;
    }
    if no_socket && explicit.is_some() {
        return Err(invalid("--socket and --no-socket are mutually exclusive"));
    }
    if no_socket {
        return Ok(WindowSocket::Off {
            reason: "--no-socket",
        });
    }
    if service {
        return Ok(WindowSocket::Off {
            reason: "--service has no window",
        });
    }
    if explicit.is_none() {
        let disabled = match no_socket_env.map(|v| v.trim().to_ascii_lowercase()) {
            None => false,
            Some(value) => match value.as_str() {
                "" | "0" | "false" | "off" | "no" => false,
                "1" | "true" | "on" | "yes" => true,
                other => {
                    return Err(invalid(format!(
                        "{ENV_NO_SOCKET}={other:?}; expected 1 or 0"
                    )));
                }
            },
        };
        if disabled {
            return Ok(WindowSocket::Off {
                reason: ENV_NO_SOCKET,
            });
        }
    }
    resolve_socket_path(explicit.as_deref(), xdg_runtime, user).map(WindowSocket::Bind)
}

pub fn run_client(options: &CliOptions) -> Result<i32, String> {
    // Spec 042-B: who is calling (shown in the window and the activity log; no authority).
    let tag = crate::client::cli_client_tag(
        std::env::var(crate::client::ENV_CLIENT_ID).ok().as_deref(),
        std::env::var(crate::client::ENV_CLIENT_NAME)
            .ok()
            .as_deref(),
    )
    .map_err(|error| error.to_string())?;
    crate::client::set_client_tag(Some(tag));
    let id = format!("cli-{}", std::process::id());
    let request = build_request(&options.method, options.params.as_deref(), &id)
        .map_err(|error| error.to_string())?;
    let line = crate::client::exchange_line(
        &options.socket,
        &request,
        std::time::Duration::from_secs(20),
    )
    .map_err(|error| format!("{}: {}", error.code, error.message))?;
    if line.trim().is_empty() {
        return Err("CLI_INVALID_RESPONSE: empty response".into());
    }
    let value: serde_json::Value =
        serde_json::from_str(&line).map_err(|error| format!("CLI_INVALID_RESPONSE: {error}"))?;
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|error| error.to_string())?
    );
    Ok(
        if value.get("ok").and_then(serde_json::Value::as_bool) == Some(true) {
            0
        } else {
            1
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::path::Path;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s027_r9_allow_evaluate_is_a_user_only_process_switch() {
        // serve: boolean switch, off by default.
        match parse_invocation(
            &args(&["serve", "--allow-evaluate", "--socket=/tmp/e.sock"]),
            None,
            None,
        )
        .unwrap()
        {
            Invocation::Serve(options) => assert!(options.allow_evaluate),
            other => panic!("unexpected invocation: {other:?}"),
        }
        match parse_invocation(&args(&["serve", "--socket=/tmp/e.sock"]), None, None).unwrap() {
            Invocation::Serve(options) => assert!(!options.allow_evaluate),
            other => panic!("unexpected invocation: {other:?}"),
        }
        // No value form: it is a switch the user types, not a setting.
        assert!(
            parse_invocation(
                &args(&["serve", "--allow-evaluate=1", "--socket=/tmp/e.sock"]),
                None,
                None
            )
            .is_err()
        );
        // A client (cli/mcp) cannot carry it to the daemon.
        let error = parse_invocation(
            &args(&[
                "cli",
                "evaluate",
                r#"{"space":"s","expression":"1"}"#,
                "--allow-evaluate",
            ]),
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s033_r4_main_world_is_a_separate_user_only_switch() {
        let serve = |extra: &[&str]| {
            let mut all = vec!["serve", "--socket=/tmp/e.sock"];
            all.extend_from_slice(extra);
            parse_invocation(&args(&all), None, None)
        };
        match serve(&["--allow-evaluate", "--allow-evaluate-main-world"]).unwrap() {
            Invocation::Serve(options) => {
                assert!(options.allow_evaluate && options.allow_evaluate_main_world)
            }
            other => panic!("unexpected invocation: {other:?}"),
        }
        // Off by default; --allow-evaluate alone never opens the main world.
        match serve(&["--allow-evaluate"]).unwrap() {
            Invocation::Serve(options) => assert!(!options.allow_evaluate_main_world),
            other => panic!("unexpected invocation: {other:?}"),
        }
        // The main-world switch needs the evaluate switch on the same command line.
        assert_eq!(
            serve(&["--allow-evaluate-main-world"]).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert!(serve(&["--allow-evaluate", "--allow-evaluate-main-world=1"]).is_err());
        // Clients cannot carry it.
        assert!(
            parse_invocation(
                &args(&[
                    "cli",
                    "evaluate",
                    r#"{"space":"s","expression":"1"}"#,
                    "--allow-evaluate-main-world"
                ]),
                None,
                None
            )
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn f16_socket_defaults_and_overrides() {
        let xdg =
            resolve_socket_path(None, Some(Path::new("/run/user/1000")), Some("alice")).unwrap();
        assert_eq!(xdg, Path::new("/run/user/1000/nautaz/nautaz.sock"));

        let fallback = resolve_socket_path(None, None, Some("alice")).unwrap();
        assert!(fallback.starts_with(std::env::temp_dir()));
        assert!(fallback.to_string_lossy().contains("nautaz-alice"));
        assert!(fallback.ends_with("nautaz.sock"));

        let explicit = resolve_socket_path(
            Some(Path::new("/tmp/custom.sock")),
            Some(Path::new("/run/user/1000")),
            Some("alice"),
        )
        .unwrap();
        assert_eq!(explicit, Path::new("/tmp/custom.sock"));

        let long = format!("/tmp/{}", "x".repeat(200));
        assert_eq!(
            resolve_socket_path(Some(Path::new(&long)), None, None)
                .unwrap_err()
                .code,
            "SOCKET_PATH_TOO_LONG"
        );
    }

    #[cfg(unix)]
    #[test]
    fn f16_serve_and_cli_argument_parsing() {
        let invocation = parse_invocation(
            &args(&[
                "serve",
                "--socket",
                "/tmp/nautaz.sock",
                "--profile",
                "/tmp/profile",
            ]),
            Some(Path::new("/run/user/1000")),
            Some("alice"),
        )
        .unwrap();
        match invocation {
            Invocation::Serve(options) => {
                assert_eq!(options.socket, Path::new("/tmp/nautaz.sock"));
                assert_eq!(options.profile.as_deref(), Some(Path::new("/tmp/profile")));
            }
            other => panic!("unexpected invocation: {other:?}"),
        }
        // Spec 017: `--cookie-source <browser>[:<profile>]` (validated by the engine).
        match parse_invocation(
            &args(&[
                "serve",
                "--cookie-source",
                "chrome:Profile 1",
                "--socket=/tmp/c.sock",
            ]),
            None,
            None,
        )
        .unwrap()
        {
            Invocation::Serve(options) => {
                assert_eq!(options.cookie_source.as_deref(), Some("chrome:Profile 1"));
                // Spec 019: per-kind output folders, both spellings.
                let serve = parse_invocation(
                    &args(&[
                        "serve",
                        "--recordings-dir",
                        "/v/rec",
                        "--screenshots-dir=/v/shots",
                        "--socket=/tmp/c.sock",
                    ]),
                    None,
                    None,
                )
                .unwrap();
                let Invocation::Serve(dirs) = serve else {
                    panic!("serve expected");
                };
                assert_eq!(
                    dirs.artifact_dirs,
                    vec![
                        (
                            nautaz_protocol::ArtifactKind::Recordings,
                            PathBuf::from("/v/rec")
                        ),
                        (
                            nautaz_protocol::ArtifactKind::Screenshots,
                            PathBuf::from("/v/shots")
                        ),
                    ]
                );
            }
            other => panic!("unexpected invocation: {other:?}"),
        }
        // F43: `--headless` is a boolean serve flag, default off (auto-detection).
        match parse_invocation(
            &args(&["serve", "--headless", "--socket=/tmp/h.sock"]),
            None,
            None,
        )
        .unwrap()
        {
            Invocation::Serve(options) => {
                assert!(options.headless);
                assert_eq!(options.socket, Path::new("/tmp/h.sock"));
            }
            other => panic!("unexpected invocation: {other:?}"),
        }
        match parse_invocation(&args(&["serve", "--socket=/tmp/h.sock"]), None, None).unwrap() {
            Invocation::Serve(options) => assert!(!options.headless),
            other => panic!("unexpected invocation: {other:?}"),
        }

        let invocation = parse_invocation(
            &args(&["cli", "status", r#"{"space":"s"}"#, "--socket=/tmp/c.sock"]),
            None,
            None,
        )
        .unwrap();
        match invocation {
            Invocation::Cli(options) => {
                assert_eq!(options.method, "status");
                assert_eq!(options.params.as_deref(), Some(r#"{"space":"s"}"#));
                assert_eq!(options.socket, Path::new("/tmp/c.sock"));
                assert_eq!(options.connect_timeout, None);
            }
            other => panic!("unexpected invocation: {other:?}"),
        }

        // Bounded connect retry while the daemon starts: flag on cli, mcp and gherkin.
        let invocation = parse_invocation(
            &args(&[
                "cli",
                "--connect-timeout",
                "2.5",
                "capabilities",
                "--socket=/tmp/c.sock",
            ]),
            None,
            None,
        )
        .unwrap();
        match invocation {
            Invocation::Cli(options) => {
                assert_eq!(options.method, "capabilities");
                assert_eq!(options.connect_timeout, Some(Duration::from_millis(2500)));
            }
            other => panic!("unexpected invocation: {other:?}"),
        }
        match parse_invocation(
            &args(&["mcp", "--connect-timeout=0", "--socket=/tmp/m.sock"]),
            None,
            None,
        )
        .unwrap()
        {
            Invocation::Mcp(options) => assert_eq!(options.connect_timeout, Some(Duration::ZERO)),
            other => panic!("unexpected invocation: {other:?}"),
        }
        match parse_invocation(
            &args(&[
                "gherkin",
                "f.feature",
                "--connect-timeout",
                "30",
                "--socket=/tmp/g.sock",
            ]),
            None,
            None,
        )
        .unwrap()
        {
            Invocation::Gherkin(options) => {
                assert_eq!(options.connect_timeout, Some(Duration::from_secs(30)))
            }
            other => panic!("unexpected invocation: {other:?}"),
        }
        for bad in [
            &["cli", "--connect-timeout", "-1", "status"][..],
            &["cli", "status", "--connect-timeout"],
        ] {
            assert_eq!(
                parse_invocation(&args(bad), None, None).unwrap_err().code,
                "INVALID_ARGUMENT"
            );
        }

        assert_eq!(
            parse_invocation(&args(&["cli"]), None, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            parse_invocation(&args(&["serve", "--bogus"]), None, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        let invocation = parse_invocation(
            &args(&["mcp", "--socket=/tmp/mcp.sock"]),
            Some(Path::new("/run/user/1000")),
            Some("alice"),
        )
        .unwrap();
        match invocation {
            Invocation::Mcp(options) => assert_eq!(options.socket, Path::new("/tmp/mcp.sock")),
            other => panic!("unexpected invocation: {other:?}"),
        }
        assert_eq!(
            parse_invocation(&args(&["mcp", "--bogus"]), None, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );

        let gherkin = parse_invocation(
            &args(&[
                "gherkin",
                "feature.feature",
                "--socket",
                "/tmp/g.sock",
                "--base-url",
                "http://127.0.0.1:9",
                "--secret",
                "PASSWORD=x",
                "--allow-console-error",
                "expected",
                "--tags",
                "@smoke,@mobile",
                "--json-report",
                "/tmp/report.json",
                "--junit",
                "/tmp/report.xml",
            ]),
            None,
            None,
        )
        .unwrap();
        match gherkin {
            Invocation::Gherkin(options) => {
                assert_eq!(options.feature, Path::new("feature.feature"));
                assert_eq!(options.socket, Path::new("/tmp/g.sock"));
                assert_eq!(options.secrets, vec!["PASSWORD=x"]);
                assert_eq!(options.tags, vec!["@smoke,@mobile"]);
            }
            other => panic!("unexpected invocation: {other:?}"),
        }
        assert!(matches!(
            parse_invocation(&args(&["--service"]), None, None).unwrap(),
            Invocation::Native
        ));
        assert!(matches!(
            parse_invocation(&args(&[]), None, None).unwrap(),
            Invocation::Native
        ));
    }

    #[test]
    fn n05_require_engine_takes_an_optional_name_next_to_other_flags() {
        let socket = if cfg!(windows) {
            r"\\.\pipe\nautaz-n05"
        } else {
            "/tmp/n05.sock"
        };
        let serve = |list: &[&str]| {
            let mut all = vec!["serve"];
            all.extend(list);
            match parse_invocation(&args(&all), None, None) {
                Ok(Invocation::Serve(options)) => Ok(options),
                Ok(other) => panic!("unexpected invocation: {other:?}"),
                Err(error) => Err(error),
            }
        };
        let firefox = Some(RequiredEngine::Named(EngineName::Firefox));
        for (list, expected) in [
            (&["--socket", socket][..], None),
            (
                &["--require-engine", "--socket", socket],
                Some(RequiredEngine::Any),
            ),
            (
                &["--socket", socket, "--require-engine"],
                Some(RequiredEngine::Any),
            ),
            (
                &["--require-engine", "firefox", "--socket", socket],
                firefox,
            ),
            (&["--socket", socket, "--require-engine=firefox"], firefox),
        ] {
            let options = serve(list).unwrap();
            assert_eq!(options.require_engine, expected, "{list:?}");
            assert_eq!(options.socket, Path::new(socket), "{list:?}");
        }
        let both = serve(&["--require-engine", "--headless", "--socket", socket]).unwrap();
        assert!(both.headless);
        assert_eq!(both.require_engine, Some(RequiredEngine::Any));
        for bad in ["--require-engine=", "--require-engine=gecko"] {
            let error = serve(&[bad, "--socket", socket]).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{bad}");
            assert!(
                error.message.contains("chromium, firefox, webkit, servo"),
                "{error}"
            );
        }
        let error = serve(&["--require-engine", "gecko", "--socket", socket]).unwrap_err();
        assert!(error.message.contains("gecko"), "{error}");
        // Spec 056 (M03): the default engine of the service.
        let options = serve(&["--engine", "firefox", "--socket", socket]).unwrap();
        assert_eq!(options.engine, Some(EngineName::Firefox));
        assert_eq!(options.require_engine, None);
        let error = serve(&["--engine", "gecko", "--socket", socket]).unwrap_err();
        assert_eq!(error.code, "ENGINE_UNKNOWN");
        serve(&["--socket", socket, "--engine"]).unwrap_err();
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s025_cli_gherkin_list_steps_dry_run_messages_and_suggest() {
        let mode = |list: &[&str]| match parse_invocation(&args(list), None, None) {
            Ok(Invocation::Gherkin(options)) => Ok(options),
            Ok(other) => panic!("unexpected invocation: {other:?}"),
            Err(error) => Err(error),
        };
        let list = mode(&["gherkin", "--list-steps"]).unwrap();
        assert_eq!(list.mode, GherkinMode::ListSteps);
        let dry = mode(&["gherkin", "f.feature", "--dry-run"]).unwrap();
        assert_eq!(dry.mode, GherkinMode::DryRun);
        assert_eq!(dry.feature, Path::new("f.feature"));
        let run = mode(&[
            "gherkin",
            "f.feature",
            "--socket",
            "/tmp/g.sock",
            "--messages",
            "m.ndjson",
        ])
        .unwrap();
        assert_eq!(run.mode, GherkinMode::Run);
        assert_eq!(run.messages.as_deref(), Some(Path::new("m.ndjson")));
        let suggest = mode(&["gherkin", "suggest", "I clik \"x\""]).unwrap();
        assert_eq!(suggest.mode, GherkinMode::Suggest("I clik \"x\"".into()));
        assert_eq!(suggest.step_timeout_ms, 5_000);
        assert_eq!(suggest.steps, None);
        for bad in [
            &["gherkin", "--list-steps", "f.feature"][..],
            &["gherkin", "f.feature", "--dry-run", "--list-steps"],
            &["gherkin", "suggest"],
            &["gherkin", "suggest", "a", "b"],
            &["gherkin", "--dry-run"],
            &[
                "gherkin",
                "f.feature",
                "--dry-run",
                "--messages=/tmp/m.ndjson",
            ],
            &["gherkin", "--list-steps", "--junit", "r.xml"],
        ] {
            assert_eq!(mode(bad).unwrap_err().code, "INVALID_ARGUMENT", "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn e044c_cli_gherkin_project_takes_no_feature_and_no_run_settings() {
        let mode = |list: &[&str]| match parse_invocation(&args(list), None, None) {
            Ok(Invocation::Gherkin(options)) => Ok(options),
            Ok(other) => panic!("unexpected invocation: {other:?}"),
            Err(error) => Err(error),
        };
        let run = mode(&[
            "gherkin",
            "--project",
            "qa/nautaz.project.json",
            "--socket",
            "/tmp/s.sock",
            "--base-url",
            "http://staging",
            "--secret",
            "PASSWORD=x",
            "--tags",
            "@smoke",
        ])
        .unwrap();
        assert_eq!(run.project, Some(PathBuf::from("qa/nautaz.project.json")));
        assert_eq!(run.feature, PathBuf::new());
        assert_eq!(run.base_url.as_deref(), Some("http://staging"));
        let out = mode(&[
            "gherkin",
            "--project",
            "p.json",
            "--artifacts-dir",
            "/tmp/qa",
        ])
        .unwrap();
        assert_eq!(out.artifacts_dir, Some(PathBuf::from("/tmp/qa")));
        assert!(mode(&["gherkin", "f.feature", "--artifacts-dir", "/tmp/qa"]).is_err());
        let dry = mode(&["gherkin", "--project=p.json", "--dry-run"]).unwrap();
        assert_eq!(dry.mode, GherkinMode::DryRun);
        for bad in [
            &["gherkin", "--project", "p.json", "f.feature"][..],
            &["gherkin", "--project", "p.json", "--retries", "1"],
            &["gherkin", "--project", "p.json", "--evidence"],
            &["gherkin", "--project", "p.json", "--junit", "r.xml"],
            &["gherkin", "--project", "p.json", "--steps", "s.json"],
            &["gherkin", "--project", "p.json", "--list-steps"],
        ] {
            assert_eq!(mode(bad).unwrap_err().code, "INVALID_ARGUMENT", "{bad:?}");
        }
    }

    // Unix paths; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn e044b_cli_gherkin_promote_ctrf_retries_and_evidence() {
        let mode = |list: &[&str]| match parse_invocation(&args(list), None, None) {
            Ok(Invocation::Gherkin(options)) => Ok(options),
            Ok(other) => panic!("unexpected invocation: {other:?}"),
            Err(error) => Err(error),
        };
        let promote = mode(&[
            "gherkin",
            "promote",
            "bundle",
            "--until",
            "7",
            "--locale=es",
            "--base-url",
            "http://x",
            "--out-dir",
            "case",
        ])
        .unwrap();
        let GherkinMode::Promote(p) = promote.mode else {
            panic!("not promote")
        };
        assert_eq!(p.timeline, PathBuf::from("bundle"));
        assert_eq!(p.until, Some(7));
        assert_eq!(p.locale, "es");
        assert_eq!(p.base_url.as_deref(), Some("http://x"));
        assert_eq!(p.out_dir, Some(PathBuf::from("case")));
        assert_eq!(p.format, PromoteFormat::Gherkin);
        for (flag, format) in [
            ("--format=playwright", PromoteFormat::Playwright),
            ("--format=all", PromoteFormat::All),
            ("--format=gherkin", PromoteFormat::Gherkin),
        ] {
            let parsed = mode(&["gherkin", "promote", "bundle", flag]).unwrap();
            let GherkinMode::Promote(p) = parsed.mode else {
                panic!("not promote")
            };
            assert_eq!(p.format, format, "{flag}");
        }
        let run = mode(&[
            "gherkin",
            "f.feature",
            "--socket",
            "/tmp/g.sock",
            "--ctrf",
            "c.json",
            "--retries",
            "2",
            "--evidence",
            "--report-locale",
            "es",
        ])
        .unwrap();
        assert_eq!(run.ctrf_report, Some(PathBuf::from("c.json")));
        assert_eq!(run.retries, 2);
        assert!(run.evidence);
        assert_eq!(run.report_locale.as_deref(), Some("es"));
        for bad in [
            &["gherkin", "promote"][..],
            &["gherkin", "promote", "a", "b"],
            &["gherkin", "promote", "a", "--until", "x"],
            &["gherkin", "promote", "a", "--until", "1", "--finding", "f"],
            &["gherkin", "promote", "a", "--locale", "fr"],
            &["gherkin", "promote", "a", "--format", "ts"],
            &["gherkin", "f.feature", "--retries", "4"],
            &["gherkin", "f.feature", "--report-locale", "es"],
            &["gherkin", "f.feature", "--dry-run", "--ctrf", "c.json"],
            &["gherkin", "f.feature", "--dry-run", "--retries", "1"],
        ] {
            assert_eq!(mode(bad).unwrap_err().code, "INVALID_ARGUMENT", "{bad:?}");
        }
    }

    // Unix paths; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s031_cli_gherkin_steps_file_and_step_timeout() {
        let mode = |list: &[&str]| match parse_invocation(&args(list), None, None) {
            Ok(Invocation::Gherkin(options)) => Ok(options),
            Ok(other) => panic!("unexpected invocation: {other:?}"),
            Err(error) => Err(error),
        };
        let run = mode(&[
            "gherkin",
            "f.feature",
            "--socket",
            "/tmp/g.sock",
            "--steps",
            "steps.nautaz.json",
            "--step-timeout",
            "9000",
        ])
        .unwrap();
        assert_eq!(run.steps.as_deref(), Some(Path::new("steps.nautaz.json")));
        assert_eq!(run.step_timeout_ms, 9_000);
        let inline = mode(&[
            "gherkin",
            "f.feature",
            "--dry-run",
            "--steps=s.json",
            "--step-timeout=1000",
        ])
        .unwrap();
        assert_eq!(inline.steps.as_deref(), Some(Path::new("s.json")));
        assert_eq!(inline.step_timeout_ms, 1_000);
        let list = mode(&["gherkin", "--list-steps", "--steps", "s.json"]).unwrap();
        assert_eq!(list.steps.as_deref(), Some(Path::new("s.json")));
        let suggest = mode(&["gherkin", "suggest", "--steps", "s.json", "I log in"]).unwrap();
        assert_eq!(suggest.mode, GherkinMode::Suggest("I log in".into()));
        assert_eq!(suggest.steps.as_deref(), Some(Path::new("s.json")));
        for bad in [
            &["gherkin", "f.feature", "--step-timeout", "999"][..],
            &["gherkin", "f.feature", "--step-timeout", "60001"],
            &["gherkin", "f.feature", "--step-timeout"],
            &["gherkin", "f.feature", "--steps"],
            &["gherkin", "suggest", "--steps"],
        ] {
            assert_eq!(mode(bad).unwrap_err().code, "INVALID_ARGUMENT", "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn w1_window_socket_defaults_overrides_and_opt_out() {
        let xdg = Some(Path::new("/run/user/1000"));
        // Default: the same endpoint `serve`/`cli`/`mcp` resolve.
        assert_eq!(
            parse_window_socket(&args(&[]), None, xdg, Some("alice")).unwrap(),
            WindowSocket::Bind(PathBuf::from("/run/user/1000/nautaz/nautaz.sock"))
        );
        // `--socket <path>` and `--socket=<path>` override it, mixed with other native flags.
        for argv in [
            &["--profile", "/tmp/p", "--socket", "/tmp/w.sock"][..],
            &["--socket=/tmp/w.sock", "--headless"][..],
        ] {
            assert_eq!(
                parse_window_socket(&args(argv), None, xdg, None).unwrap(),
                WindowSocket::Bind(PathBuf::from("/tmp/w.sock"))
            );
        }
        // Opt-out: flag or env; the flag wins over env and an explicit --socket over env.
        assert!(matches!(
            parse_window_socket(&args(&["--no-socket"]), None, xdg, None).unwrap(),
            WindowSocket::Off { .. }
        ));
        for value in ["1", "true", "ON", "yes"] {
            assert!(matches!(
                parse_window_socket(&args(&[]), Some(value), xdg, None).unwrap(),
                WindowSocket::Off { .. }
            ));
        }
        for value in ["", "0", "false", "off", "no"] {
            assert!(matches!(
                parse_window_socket(&args(&[]), Some(value), xdg, None).unwrap(),
                WindowSocket::Bind(_)
            ));
        }
        assert_eq!(
            parse_window_socket(&args(&["--socket", "/tmp/w.sock"]), Some("1"), xdg, None).unwrap(),
            WindowSocket::Bind(PathBuf::from("/tmp/w.sock"))
        );
        // `--service` never opens the window, so it never binds the default socket.
        assert!(matches!(
            parse_window_socket(&args(&["--service"]), None, xdg, None).unwrap(),
            WindowSocket::Off { .. }
        ));
        // Errors are explicit, never a silent fallback.
        for argv in [
            &["--socket"][..],
            &["--socket="][..],
            &["--socket", "/tmp/w.sock", "--no-socket"][..],
        ] {
            assert_eq!(
                parse_window_socket(&args(argv), None, xdg, None)
                    .unwrap_err()
                    .code,
                "INVALID_ARGUMENT",
                "{argv:?}"
            );
        }
        assert_eq!(
            parse_window_socket(&args(&[]), Some("maybe"), xdg, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        let long = format!("--socket=/tmp/{}", "x".repeat(200));
        assert_eq!(
            parse_window_socket(&args(&[&long]), None, xdg, None)
                .unwrap_err()
                .code,
            "SOCKET_PATH_TOO_LONG"
        );
    }

    #[test]
    fn f16_cli_request_shape_and_validation() {
        let request = build_request("status", Some(r#"{"space":"s"}"#), "cli-1").unwrap();
        let value: serde_json::Value = serde_json::from_str(&request).unwrap();
        assert_eq!(value["id"], "cli-1");
        assert_eq!(value["method"], "status");
        assert_eq!(value["params"]["space"], "s");

        let request = build_request("capabilities", None, "cli-2").unwrap();
        let value: serde_json::Value = serde_json::from_str(&request).unwrap();
        assert!(value.get("params").is_none());

        assert_eq!(
            build_request("", None, "id").unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            build_request("status", Some("[]"), "id").unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            parse_invocation(&args(&["cli", "status", "not-json"]), None, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
    }
}
