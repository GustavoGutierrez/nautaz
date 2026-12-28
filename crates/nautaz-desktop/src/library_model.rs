//! Spec 057 (N07–N11): pure parts of the «Proyectos» and «Informes» pages (TDD): what the
//! port answers, turned into what the pages show, and the state of a run.
//!
//! Every text of a project or a report is data someone else wrote: it is shown as plain
//! text, on one line, without control or text-direction characters.

use crate::i18n::Locale;
use crate::inspector_model::{format_duration, format_size};
use crate::library_i18n::{LibKey as K, count, tr_lib, tr_lib_n};
use serde_json::Value;
use std::collections::BTreeSet;

/// One line without characters that move, hide or reorder others.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(plain)
}

fn texts(value: &Value) -> Vec<String> {
    items(value).iter().filter_map(text).collect()
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// A failure in words, with its technical detail (`CODE: message`) apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
    /// Names of the secrets a run lacks.
    pub missing: Vec<String>,
}

impl Failure {
    pub fn parse(error: &Value) -> Self {
        Self {
            code: text(&error["code"]).unwrap_or_else(|| "UNKNOWN".into()),
            message: text(&error["message"]).unwrap_or_default(),
            missing: texts(&error["details"]["missing"]),
        }
    }

    pub fn key(&self) -> K {
        match self.code.as_str() {
            "PROJECT_NOT_FOUND" => K::FailNotProject,
            "PROJECT_EXISTS" => K::FailExists,
            "PROJECT_INVALID" | "PROJECT_PATH_UNSUPPORTED" => K::FailInvalid,
            "PROJECT_MISSING" => K::FailMissing,
            "PROJECT_UNREADABLE" => K::FailUnreadable,
            "PROJECT_WRITE_FAILED" => K::FailWrite,
            "PROJECT_LIMIT" => K::FailLimit,
            "PROJECTS_FILE_INVALID" => K::FailList,
            "PROJECTS_FILE_NEWER" => K::FailListNewer,
            "PROJECTS_WRITE_FAILED" | "PROJECTS_NO_CONFIG_DIR" => K::FailListWrite,
            "PROJECT_SECRETS_MISSING" => K::WhySecrets,
            "ENGINE_NOT_INSTALLED" => K::WhyEngine,
            "SOCKET_CONNECT" => K::FailConnect,
            "REPORT_NOT_FOUND" => K::FailReportGone,
            "REPORT_REFUSED" => K::RefusedHint,
            "REPORT_HTML_MISSING" => K::WhyNoPage,
            "OPEN_FAILED" | "NO_DESKTOP_SESSION" => K::FailOpen,
            _ => K::FailOther,
        }
    }

    pub fn words(&self, locale: Locale) -> String {
        tr_lib_n(locale, self.key(), secret_names(&self.missing))
    }

    pub fn detail(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }
}

/// The variables a secret comes from; never a value.
pub fn secret_names(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|n| format!("NAUTAZ_SECRET_{n}")).collect();
    names.join(", ")
}

// ---------------------------------------------------------------------------------------
// Projects.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub location: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suite {
    pub id: String,
    pub features: u64,
    pub scenarios: u64,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub base_url: Option<String>,
    pub valid: bool,
    pub missing: bool,
    pub problems: Vec<Problem>,
    pub problems_cut: bool,
    pub suites: Vec<Suite>,
    pub viewports: Vec<String>,
    pub secrets: Vec<String>,
    pub secrets_missing: Vec<String>,
    pub last_used: Option<u64>,
}

impl Project {
    pub fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            id: value["id"].as_str()?.to_owned(),
            name: text(&value["name"]).unwrap_or_default(),
            folder: text(&value["folder"]).unwrap_or_default(),
            base_url: text(&value["baseUrl"]),
            valid: value["valid"] == true,
            missing: value["missing"] == true,
            problems: items(&value["problems"])
                .iter()
                .map(|problem| Problem {
                    location: text(&problem["location"]),
                    message: text(&problem["message"]).unwrap_or_default(),
                })
                .collect(),
            problems_cut: value["problemsTruncated"] == true,
            suites: items(&value["suites"])
                .iter()
                .map(|suite| Suite {
                    id: text(&suite["id"]).unwrap_or_default(),
                    features: items(&suite["features"]).len() as u64,
                    scenarios: suite["scenarios"].as_u64().unwrap_or(0),
                    tags: texts(&suite["tags"]),
                })
                .collect(),
            viewports: items(&value["viewports"])
                .iter()
                .map(|viewport| {
                    let side = |name: &str| viewport[name].as_u64().unwrap_or(0);
                    let id = text(&viewport["id"]).unwrap_or_default();
                    format!("{id} ({} × {})", side("width"), side("height"))
                })
                .collect(),
            secrets: texts(&value["secrets"]["needed"]),
            secrets_missing: texts(&value["secrets"]["missing"]),
            last_used: value["lastUsedAt"].as_u64(),
        })
    }

    pub fn state(&self) -> K {
        match (self.missing, self.valid) {
            (true, _) => K::ProjectMissing,
            (_, true) => K::ProjectReady,
            _ => K::ProjectInvalid,
        }
    }

    pub fn scenarios(&self) -> u64 {
        self.suites.iter().map(|suite| suite.scenarios).sum()
    }

    /// `2 suites · 5 escenarios`.
    pub fn summary(&self, locale: Locale) -> String {
        format!(
            "{} · {}",
            count(
                locale,
                self.suites.len() as u64,
                K::SuitesOne,
                K::SuitesMany
            ),
            count(locale, self.scenarios(), K::ScenariosOne, K::ScenariosMany),
        )
    }

    /// Why it cannot run now; the first thing to fix (N08).
    pub fn blocked(&self, window: WindowFacts) -> Option<K> {
        let checks = [
            (window.running, K::WhyRunning),
            (self.missing, K::WhyMissing),
            (!self.valid, K::WhyInvalid),
            (!window.socket, K::WhySocket),
            (!window.browser, K::WhyEngine),
            (!self.secrets_missing.is_empty(), K::WhySecrets),
        ];
        checks.into_iter().find(|(is, _)| *is).map(|(_, why)| why)
    }
}

/// What a run needs of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFacts {
    pub browser: bool,
    pub socket: bool,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projects {
    pub list: Vec<Project>,
    pub problem: Option<Failure>,
}

impl Projects {
    pub fn parse(value: &Value) -> Self {
        Self {
            list: items(&value["projects"])
                .iter()
                .filter_map(Project::parse)
                .collect(),
            problem: value["problem"]
                .is_object()
                .then(|| Failure::parse(&value["problem"])),
        }
    }

    pub fn get(&self, id: &str) -> Option<&Project> {
        self.list.iter().find(|project| project.id == id)
    }
}

// ---------------------------------------------------------------------------------------
// A run.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Starting,
    Running,
    /// The child ended and said how.
    Finished {
        result: ResultKind,
        report: Option<String>,
        passed: Option<u64>,
        failed: Option<u64>,
    },
    /// Nothing started and nothing was written.
    Refused(Failure),
    /// The child ended without a word: never a pass.
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub project: String,
    pub name: String,
    pub phase: Phase,
    pub cancelling: bool,
    pub cells: u64,
    pub done: u64,
    pub current: BTreeSet<String>,
}

impl Run {
    pub fn new(project: &Project) -> Self {
        Self {
            project: project.id.clone(),
            name: project.name.clone(),
            phase: Phase::Starting,
            cancelling: false,
            cells: 0,
            done: 0,
            current: BTreeSet::new(),
        }
    }

    pub fn active(&self) -> bool {
        matches!(self.phase, Phase::Starting | Phase::Running)
    }

    /// One line of `nautaz projects run --events`.
    pub fn apply(&mut self, event: &Value) {
        if !self.active() {
            return;
        }
        let cell = text(&event["cell"]).unwrap_or_default();
        match event["event"].as_str() {
            Some("started") => {
                self.phase = Phase::Running;
                self.cells = event["cells"].as_u64().unwrap_or(0);
            }
            Some("cellStarted") => {
                self.current.insert(cell);
            }
            Some("cellFinished") => {
                self.current.remove(&cell);
                self.done += 1;
            }
            Some("refused") => self.phase = Phase::Refused(Failure::parse(&event["error"])),
            Some("finished") => {
                let result = &event["result"];
                self.phase = Phase::Finished {
                    result: ResultKind::parse(&result["result"]),
                    report: result["report"].as_str().map(str::to_owned),
                    passed: result["tests"]["passed"].as_u64(),
                    failed: result["tests"]["failed"].as_u64(),
                };
            }
            _ => {}
        }
    }

    /// Nothing of the run is left.
    pub fn ended(&mut self) {
        if self.active() {
            self.phase = Phase::Interrupted;
        }
        self.current.clear();
    }

    pub fn headline(&self, locale: Locale) -> String {
        let key = match &self.phase {
            _ if self.cancelling && self.active() => K::RunCancelling,
            Phase::Starting => K::RunStarting,
            Phase::Running => {
                let progress = format!("{} / {}", self.done, self.cells);
                return tr_lib_n(locale, K::RunProgress, progress);
            }
            Phase::Finished { result, .. } => match result {
                ResultKind::Passed => K::RunPassed,
                ResultKind::Failed => K::RunFailed,
                ResultKind::Cancelled => K::RunCancelled,
                ResultKind::Unknown => K::RunUnknown,
            },
            Phase::Refused(_) => K::RunRefused,
            Phase::Interrupted => K::RunInterrupted,
        };
        tr_lib(locale, key).to_owned()
    }

    /// The cells going on, the counts of the tests, or why it did not start.
    pub fn detail(&self, locale: Locale) -> Option<String> {
        match &self.phase {
            Phase::Running if !self.current.is_empty() => {
                Some(self.current.iter().cloned().collect::<Vec<_>>().join(", "))
            }
            Phase::Finished { passed, failed, .. } => tests_text(locale, *passed, *failed),
            Phase::Refused(failure) => Some(failure.words(locale)),
            _ => None,
        }
    }
}

fn tests_text(locale: Locale, passed: Option<u64>, failed: Option<u64>) -> Option<String> {
    let mut parts = vec![tr_lib_n(locale, K::TestsPassed, passed?)];
    if let Some(failed) = failed.filter(|failed| *failed > 0) {
        parts.push(tr_lib_n(locale, K::TestsFailed, failed));
    }
    Some(parts.join(" · "))
}

// ---------------------------------------------------------------------------------------
// Reports.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultKind {
    Passed,
    Failed,
    Cancelled,
    Unknown,
}

impl ResultKind {
    pub const ALL: [ResultKind; 4] = [
        ResultKind::Passed,
        ResultKind::Failed,
        ResultKind::Cancelled,
        ResultKind::Unknown,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ResultKind::Passed => "passed",
            ResultKind::Failed => "failed",
            ResultKind::Cancelled => "cancelled",
            ResultKind::Unknown => "unknown",
        }
    }

    /// Anything unexpected has no result.
    pub fn parse(value: &Value) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| value == kind.id())
            .unwrap_or(ResultKind::Unknown)
    }

    pub fn key(self) -> K {
        match self {
            ResultKind::Passed => K::Passed,
            ResultKind::Failed => K::Failed,
            ResultKind::Cancelled => K::Cancelled,
            ResultKind::Unknown => K::Unknown,
        }
    }
}

/// How a report reads at a glance: icon and color go with the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Bad,
    Warning,
    Quiet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub id: String,
    pub evidence: bool,
    pub state: String,
    pub name: String,
    pub project: Option<String>,
    pub at_ms: u64,
    pub date_from_folder: bool,
    pub duration_ms: Option<u64>,
    pub result: ResultKind,
    pub passed: Option<u64>,
    pub failed: Option<u64>,
    /// `None`: the report does not say.
    pub engine: Option<String>,
    pub bytes: u64,
    pub bytes_cut: bool,
    pub html: bool,
    pub dir: String,
}

impl Report {
    pub fn parse(value: &Value) -> Option<Self> {
        let name_of = |engine: &Value| {
            text(&engine["name"]).map(|name| {
                let name = nautaz_protocol::EngineName::parse(&name)
                    .map_or(name, |engine| crate::observe::engine_name(engine).into());
                match text(&engine["version"]) {
                    Some(version) => format!("{name} {version}"),
                    None => name,
                }
            })
        };
        // Spec 056 (M07): a run on several engines names them all.
        let several: Vec<String> = items(&value["engines"])
            .iter()
            .filter_map(name_of)
            .collect();
        let engine = match several.is_empty() {
            true => name_of(&value["engine"]),
            false => Some(several.join(", ")),
        };
        Some(Self {
            id: value["id"].as_str()?.to_owned(),
            evidence: value["kind"] == "evidence",
            state: value["state"].as_str()?.to_owned(),
            name: text(&value["name"]).unwrap_or_default(),
            project: text(&value["project"]),
            at_ms: value["startedAt"].as_u64().unwrap_or(0),
            date_from_folder: value["dateFrom"] != "report",
            duration_ms: value["durationMs"].as_u64(),
            result: ResultKind::parse(&value["result"]),
            passed: value["tests"]["passed"].as_u64(),
            failed: value["tests"]["failed"].as_u64(),
            engine,
            bytes: value["bytes"].as_u64().unwrap_or(0),
            bytes_cut: value["bytesTruncated"] == true,
            html: value["html"] == true,
            dir: text(&value["dir"]).unwrap_or_default(),
        })
    }

    pub fn readable(&self) -> bool {
        self.state == "ok"
    }

    /// The result, or what is wrong with the report.
    pub fn status(&self) -> (K, Tone) {
        match self.state.as_str() {
            "ok" => {
                let tone = match self.result {
                    ResultKind::Passed => Tone::Good,
                    ResultKind::Failed => Tone::Bad,
                    ResultKind::Cancelled => Tone::Warning,
                    ResultKind::Unknown => Tone::Quiet,
                };
                (self.result.key(), tone)
            }
            "incomplete" => (K::Incomplete, Tone::Warning),
            "unknownSchema" => (K::UnknownSchema, Tone::Warning),
            "tooLarge" => (K::TooLarge, Tone::Warning),
            "refused" => (K::Refused, Tone::Warning),
            _ => (K::Unreadable, Tone::Warning),
        }
    }

    /// Why there is nothing to show inside.
    pub fn hint(&self) -> Option<K> {
        match self.state.as_str() {
            "ok" => None,
            "incomplete" => Some(K::IncompleteHint),
            "unknownSchema" => Some(K::UnknownSchemaHint),
            "tooLarge" => Some(K::TooLargeHint),
            "refused" => Some(K::RefusedHint),
            _ => Some(K::UnreadableHint),
        }
    }

    pub fn title(&self, locale: Locale) -> String {
        match &self.project {
            Some(project) => project.clone(),
            None if self.evidence => tr_lib(locale, K::Evidence).to_owned(),
            None => self.name.clone(),
        }
    }

    pub fn size(&self, locale: Locale) -> String {
        let size = format_size(locale, self.bytes.min(i64::MAX as u64) as i64);
        if self.bytes_cut {
            tr_lib_n(locale, K::AtLeast, size)
        } else {
            size
        }
    }

    /// Second line of its row: date, engine and size.
    pub fn line(&self, locale: Locale, offset_s: i64) -> String {
        let engine = match &self.engine {
            Some(engine) => short_engine(engine),
            None => tr_lib(locale, K::EngineUnknown).to_owned(),
        };
        format!(
            "{} · {engine} · {}",
            format_date(self.at_ms, offset_s),
            self.size(locale)
        )
    }

    pub fn facts(&self, locale: Locale, offset_s: i64) -> Vec<(String, String)> {
        let missing = || tr_lib(locale, K::NotRecorded).to_owned();
        let date = format_date(self.at_ms, offset_s);
        let date = if self.date_from_folder {
            tr_lib_n(locale, K::DateFolder, date)
        } else {
            date
        };
        let mut facts = vec![(K::Date, date)];
        if self.readable() {
            let duration = self.duration_ms.map(|ms| format_duration(locale, ms));
            facts.push((K::Duration, duration.unwrap_or_else(missing)));
            let tests = tests_text(locale, self.passed, self.failed);
            facts.push((K::Tests, tests.unwrap_or_else(missing)));
        }
        facts.push((K::Engine, self.engine.clone().unwrap_or_else(missing)));
        if self.state != "refused" {
            facts.push((K::Size, self.size(locale)));
        }
        facts.push((K::Files, self.dir.clone()));
        facts
            .into_iter()
            .map(|(key, value)| (tr_lib(locale, key).to_owned(), value))
            .collect()
    }
}

/// `Chromium 154.0.7544.2` → `Chromium 154`.
fn short_engine(engine: &str) -> String {
    match engine.split_once(' ') {
        Some((name, version)) => {
            let major = version.split(['.', '+']).next().unwrap_or(version);
            format!("{name} {major}")
        }
        None => engine.to_owned(),
    }
}

/// `2026-12-08 14:03`, in local time (`offset_s` east of UTC).
pub fn format_date(unix_ms: u64, offset_s: i64) -> String {
    let minutes = (unix_ms / 1000).min(253_402_300_799) as i64 / 60 + offset_s / 60;
    let (days, minute) = (minutes.div_euclid(1440), minutes.rem_euclid(1440));
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        minute / 60,
        minute % 60
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Period {
    #[default]
    All,
    Day,
    Week,
    Month,
}

impl Period {
    pub const ALL: [Period; 4] = [Period::All, Period::Day, Period::Week, Period::Month];

    pub fn id(self) -> &'static str {
        match self {
            Period::All => "all",
            Period::Day => "day",
            Period::Week => "week",
            Period::Month => "month",
        }
    }

    pub fn key(self) -> K {
        match self {
            Period::All => K::AllDates,
            Period::Day => K::LastDay,
            Period::Week => K::LastWeek,
            Period::Month => K::LastMonth,
        }
    }

    pub fn since(self, now_ms: u64) -> Option<u64> {
        let days = match self {
            Period::All => return None,
            Period::Day => 1,
            Period::Week => 7,
            Period::Month => 30,
        };
        Some(now_ms.saturating_sub(days * 86_400_000))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filters {
    /// Id of a registered project.
    pub project: Option<String>,
    pub result: Option<ResultKind>,
    pub period: Period,
}

impl Filters {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reports {
    pub list: Vec<Report>,
    pub cut: bool,
    /// Places with reports that could not be read, in words.
    pub sources: Vec<(K, Option<String>)>,
}

impl Reports {
    pub fn parse(value: &Value) -> Self {
        Self {
            list: items(&value["reports"])
                .iter()
                .filter_map(Report::parse)
                .collect(),
            cut: value["truncated"] == true,
            sources: items(&value["sources"])
                .iter()
                .filter_map(|source| {
                    let key = match source["state"].as_str()? {
                        "ok" | "empty" => return None,
                        "projectMissing" => K::SourceMissing,
                        "projectInvalid" => K::SourceInvalid,
                        "outside" => K::SourceOutside,
                        _ => K::SourceUnreadable,
                    };
                    Some((key, text(&source["project"])))
                })
                .collect(),
        }
    }

    pub fn source_notes(&self, locale: Locale) -> Vec<String> {
        self.sources
            .iter()
            .map(|(key, project)| {
                let place = project.as_deref();
                tr_lib_n(
                    locale,
                    *key,
                    place.unwrap_or(tr_lib(locale, K::SourceEvidence)),
                )
            })
            .collect()
    }
}

/// One line of the detail: something that ran, how it went and why it failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub tone: Tone,
    pub state: Option<K>,
    pub title: String,
    pub note: Option<String>,
}

/// What `nautaz reports show` adds to the row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Detail {
    pub cells: Vec<Line>,
    pub failures: Vec<Line>,
    pub steps: Vec<Line>,
    pub cut: bool,
}

impl Detail {
    pub fn parse(value: &Value, locale: Locale) -> Self {
        let status = |value: &Value| match value.as_str() {
            Some("passed") => (Tone::Good, Some(K::Passed)),
            Some("notRun") => (Tone::Warning, Some(K::NotRun)),
            Some("failed" | "error") => (Tone::Bad, Some(K::Failed)),
            _ => (Tone::Quiet, Some(K::Unknown)),
        };
        let mut cut = ["cellsTruncated", "failuresTruncated", "stepsTruncated"]
            .iter()
            .any(|name| value[*name] == true);
        let mut cells = Vec::new();
        for cell in items(&value["cells"]) {
            cut |= cell["featuresTruncated"] == true;
            let (tone, state) = status(&cell["status"]);
            let viewport = &cell["viewport"];
            let mut title = text(&cell["id"]).unwrap_or_default();
            if let (Some(w), Some(h)) = (viewport["width"].as_u64(), viewport["height"].as_u64()) {
                title = format!("{title} ({w} × {h})");
            }
            let errors: Vec<String> = items(&cell["features"])
                .iter()
                .filter_map(|feature| text(&feature["error"]))
                .collect();
            let duration = cell["durationMs"]
                .as_u64()
                .map(|ms| format_duration(locale, ms));
            cells.push(Line {
                tone,
                state,
                title,
                note: if errors.is_empty() {
                    duration
                } else {
                    Some(errors.join(" · "))
                },
            });
        }
        let failures = items(&value["failures"])
            .iter()
            .map(|test| Line {
                tone: Tone::Bad,
                state: None,
                title: text(&test["name"]).unwrap_or_default(),
                note: text(&test["message"]),
            })
            .collect();
        let steps = items(&value["steps"])
            .iter()
            .map(|step| {
                let ok = step["ok"].as_bool();
                Line {
                    tone: match ok {
                        Some(true) => Tone::Good,
                        Some(false) => Tone::Bad,
                        None => Tone::Quiet,
                    },
                    state: None,
                    title: format!(
                        "{}  {}",
                        format_duration(locale, step["atMs"].as_u64().unwrap_or(0)),
                        text(&step["op"]).unwrap_or_default()
                    ),
                    note: text(&step["code"]),
                }
            })
            .collect();
        Self {
            cells,
            failures,
            steps,
            cut,
        }
    }
}

#[cfg(test)]
#[path = "library_model_tests.rs"]
mod tests;
