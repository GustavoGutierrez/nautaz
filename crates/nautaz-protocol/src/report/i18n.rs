//! Spec 044-A: report chrome strings per locale (never run data).
//!
//! Every string is an arm of an exhaustive `match` per locale: a key without a
//! translation in both `en` and `es` fails to compile (same pattern as the desktop i18n).
//! Numbers and dates are formatted here, deterministically, without the system locale.

use super::super::*;

use serde::Serialize;

/// Report language. English is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportLocale {
    #[default]
    En,
    Es,
}
impl ReportLocale {
    pub const ALL: [ReportLocale; 2] = [ReportLocale::En, ReportLocale::Es];
    pub fn code(self) -> &'static str {
        match self {
            ReportLocale::En => "en",
            ReportLocale::Es => "es",
        }
    }
    pub fn parse(code: &str) -> Result<Self, CommandError> {
        match code {
            "en" => Ok(ReportLocale::En),
            "es" => Ok(ReportLocale::Es),
            other => Err(CommandError::invalid_argument(format!(
                "locale must be en or es; got {other:?}"
            ))),
        }
    }
    pub fn text(self, key: ReportKey) -> &'static str {
        match self {
            ReportLocale::En => en(key),
            ReportLocale::Es => es(key),
        }
    }
    /// Integer with a thousands separator (`12,345` / `12.345`).
    pub fn int(self, value: u64) -> String {
        let digits = value.to_string();
        let sep = match self {
            ReportLocale::En => ',',
            ReportLocale::Es => '.',
        };
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(sep);
            }
            out.push(c);
        }
        out
    }
    /// One decimal (`1.5` / `1,5`).
    pub fn decimal(self, value: f64) -> String {
        let text = format!("{:.1}", (value * 10.0).round() / 10.0);
        match self {
            ReportLocale::En => text,
            ReportLocale::Es => text.replace('.', ","),
        }
    }
    /// Byte size with binary units (`512 B`, `1.5 KiB`, `20.0 MiB`).
    pub fn bytes(self, value: u64) -> String {
        const KIB: f64 = 1024.0;
        let v = value as f64;
        if value < 1024 {
            format!("{} B", self.int(value))
        } else if v < KIB * KIB {
            format!("{} KiB", self.decimal(v / KIB))
        } else if v < KIB * KIB * KIB {
            format!("{} MiB", self.decimal(v / KIB / KIB))
        } else {
            format!("{} GiB", self.decimal(v / KIB / KIB / KIB))
        }
    }
    /// Milliseconds (`1,234 ms`).
    pub fn ms(self, value: u64) -> String {
        format!("{} ms", self.int(value))
    }
    /// UTC wall-clock time of a run timestamp (`2026-12-08 10:15:03 UTC` /
    /// `08/12/2026 10:15:03 UTC`). `0` (unknown) is an empty string.
    pub fn datetime(self, unix_ms: u64) -> String {
        if unix_ms == 0 {
            return String::new();
        }
        let seconds = (unix_ms / 1_000) as i64;
        let (year, month, day) = crate::state::civil_from_days(seconds.div_euclid(86_400));
        let rest = seconds.rem_euclid(86_400);
        let (h, m, s) = (rest / 3_600, rest % 3_600 / 60, rest % 60);
        match self {
            ReportLocale::En => format!("{year:04}-{month:02}-{day:02} {h:02}:{m:02}:{s:02} UTC"),
            ReportLocale::Es => format!("{day:02}/{month:02}/{year:04} {h:02}:{m:02}:{s:02} UTC"),
        }
    }
}

macro_rules! report_keys {
    ($($key:ident),* $(,)?) => {
        /// One string of the report chrome.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ReportKey { $($key),* }
        impl ReportKey {
            pub const ALL: &'static [ReportKey] = &[$(ReportKey::$key),*];
            /// `ReportTitle` → `report_title` (the `{{t_report_title}}` template name).
            pub fn snake_name(self) -> String {
                let name = match self { $(ReportKey::$key => stringify!($key)),* };
                let mut out = String::new();
                for (i, c) in name.chars().enumerate() {
                    if c.is_ascii_uppercase() {
                        if i > 0 { out.push('_'); }
                        out.push(c.to_ascii_lowercase());
                    } else {
                        out.push(c);
                    }
                }
                out
            }
            pub fn from_snake(name: &str) -> Option<ReportKey> {
                Self::ALL.iter().copied().find(|key| key.snake_name() == name)
            }
        }
    };
}

report_keys!(
    ReportTitle,
    RunLabel,
    IssuedBy,
    PreparedFor,
    SkipToContent,
    ReplayNote,
    SummaryTitle,
    StepsCount,
    FailedSteps,
    AssertionsCount,
    AssertionsFailed,
    FindingsCount,
    FindingsFailed,
    ConsoleErrors,
    FailedRequests,
    AttachmentsCount,
    FiltersTitle,
    FilterSpace,
    FilterSeverity,
    FilterType,
    FilterAll,
    Showing,
    PrevStep,
    NextStep,
    ConditionsTitle,
    Product,
    Engine,
    OperatingSystem,
    Viewport,
    DevicePixelRatio,
    Emulation,
    NetworkConditions,
    RealNetwork,
    NoEmulation,
    Spaces,
    Started,
    Stopped,
    StillRecording,
    ScenariosTitle,
    StepsTitle,
    ColSeq,
    ColTime,
    ColAction,
    ColDetails,
    ColResult,
    ColDuration,
    ColNavigation,
    ColFrame,
    ColStatus,
    ColSeverity,
    ColRule,
    ColElement,
    ColSummary,
    ColLevel,
    ColMessage,
    ColSource,
    ColUrl,
    ColMethod,
    ColError,
    ColType,
    ColScenario,
    ColAttempts,
    AssertionsTitle,
    Expected,
    Actual,
    DiffImage,
    ActualImage,
    FindingsTitle,
    ConsoleTitle,
    NetworkTitle,
    TotalRequests,
    ReceivedBytes,
    FramesTitle,
    FrameCaption,
    CoverageTitle,
    ProfileLabel,
    ProfileShare,
    ProfileFull,
    VisualNotRedacted,
    HiddenSections,
    ExcludedItems,
    AttachmentsHash,
    ManifestHash,
    GeneratedWith,
    Empty,
    StatusSkipped,
    StatusPass,
    StatusFail,
    StatusReview,
    StatusUnsupported,
    SeverityInfo,
    TypeStep,
    TypeAssertion,
    TypeFinding,
    TypeConsole,
    TypeNetwork,
    TypeEvent,
    TypeFrame,
    NoteEntriesDropped,
    NoteFramesDropped,
    NoteMissedEvents,
    NoteMissingAttachment,
    NoteNetworkTruncated,
    NoteFindingsTruncated,
    NoteConsoleErrorsOnly,
    NoteVideosNotEmbedded,
    NotePageHtmlNotKept,
    NoteOldSchema,
    NoteSecretsRedacted,
    NoteFileNamesRedacted,
    NoteAuditPartial,
    RuleNameInteractive,
    RuleImgAlt,
    RuleFormLabel,
    RuleOverflowDocument,
    RuleOverflowElement,
    RuleContrastText,
    SeverityCritical,
    SeveritySerious,
    SeverityModerate,
    SeverityMinor,
    RedactionApplied,
    BrandingAdjusted,
    Duration,
    ChartsTitle,
    ChartOutcome,
    ChartSeverity,
    ChartRules,
    ChartViewports,
    ChartTimeline,
    ChartNetworkStatus,
    ChartNetworkType,
    TableView,
    Other,
    AxisMsFromStart,
    ColCount,
    ColShare,
    Contents,
    A11yDisclaimer,
    ColSpace,
    ColViewport,
    Help,
    FontNotice,
    EventsInline,
    NoAssertions,
    NoFindings,
    NoConsole,
    NoFailedRequests,
    NoFrames,
    NoSteps,
    ReplayTitle,
    ReplayIntro,
    ReplayControls,
    ReplayPlay,
    ReplayPause,
    ReplayPrev,
    ReplayNext,
    ReplaySpeed,
    ReplayTime,
    ReplayNoFrame,
    ReplayEmpty,
    CaseTitle,
    CaseIntro,
    CaseSource,
    CaseNotes,
    CaseFeature,
    CasePlan,
    CaseRun,
    CaseNone,
    NoteSnapshotsDropped,
    ReplayKeys,
    ReplayBefore,
    ReplayAfter,
    ReplayNoBefore,
    ReplayStepLink,
    ReplayDetails,
    TabPage,
    TabNetwork,
    TabConsole,
    PageText,
    PageAx,
    PageFromStep,
    PageCut,
    PageNoRows,
    PageOff,
    PageNone,
    PageDropped,
    PageFailed,
    NetNone,
    NetOff,
    ConsoleNone,
    ConsoleOff,
    BeforeFirstStep,
    LinkDuring,
    CaseSpec,
    CaseSpecIntro,
    CaseSpecOmitted,
    Copy,
    Copied,
    ColReason,
    StatusOmitted,
    TimelineCapped,
    Locator,
    Missing,
    DiagnosticsTitle,
    DiagnosticsIntro,
    WaterfallTitle,
    WaterfallCapped,
    PhaseConnection,
    PhaseWaiting,
    PhaseDownload,
    PhaseTotal,
    PhaseOpen,
    ColStep,
    ColStart,
    ColPhases,
    CorrelationTitle,
    ColRequests,
    ColConsoleErrors,
    NoCorrelation,
    LabTitle,
    LabNote,
    ColMetric,
    ColSamples,
    ColMedian,
    ColRange,
    ColNote,
    InsightsTitle,
    InsightsNote,
    NoInsightFindings,
    AttributionTitle,
    ColSavings,
    ColHint,
    ColEvidence,
    ColValue,
    PhaseLoadDelay,
    PhaseLoadTime,
    PhaseRenderDelay,
    PhaseInputDelay,
    PhaseProcessing,
    PhasePresentation,
    ShiftCount,
    AnonymousFunction,
    InsightRuleLcpBreakdown,
    InsightRuleRenderBlocking,
    InsightRuleDocumentLatency,
    InsightRuleImageDelivery,
    InsightRuleClsCulprits,
    InsightRuleLongTasks,
    InsightRuleThirdParties,
    InsightRuleCacheHeaders,
    HintLcpTtfb,
    HintLcpLoadDelay,
    HintLcpLoadTime,
    HintLcpRenderDelay,
    HintRenderBlocking,
    HintDocumentLatency,
    HintImageDelivery,
    HintClsCulprits,
    HintLongTask,
    HintThirdParties,
    HintCacheHeaders,
    CompareTitle,
    CompareIntro,
    ColBase,
    ColThisRun,
    ColDifference,
    ConditionsDiffer,
    ConditionsUnknown,
    Partial,
    Compared,
    NoRequests,
    LinkAfter,
    ReasonNotMeasured,
    ReasonNoTrace,
    ReasonNotReported,
    ReasonNoInteraction,
    ReasonCrossOrigin,
    ReasonNoResourceTiming,
    ReasonNavigation,
    ReasonMissingBoth,
    ReasonMissingBase,
    ReasonMissingChange,
    MetricTbt,
    MetricLongTasks,
    MetricLayoutShifts,
    MetricLoad,
    ColCell,
    ColReport,
    OpenReport,
    AttemptN,
    Flaky,
    RetriesTitle,
    FilterText,
);

fn en(key: ReportKey) -> &'static str {
    use ReportKey::*;
    match key {
        ReportTitle => "QA evidence report",
        RunLabel => "Run",
        IssuedBy => "Issued by",
        PreparedFor => "Prepared for",
        SkipToContent => "Skip to the summary",
        ReplayNote => {
            "This report only shows recorded evidence. Opening it never re-executes anything or contacts the tested site."
        }
        SummaryTitle => "Summary",
        StepsCount => "Steps",
        FailedSteps => "Failed",
        AssertionsCount => "Assertions",
        AssertionsFailed => "Failed",
        FindingsCount => "Findings",
        FindingsFailed => "Failing",
        ConsoleErrors => "Console errors",
        FailedRequests => "Failed requests",
        AttachmentsCount => "Attachments",
        FiltersTitle => "Filters",
        FilterSpace => "Space",
        FilterSeverity => "Severity",
        FilterType => "Type",
        FilterAll => "All",
        Showing => "Rows shown",
        PrevStep => "Previous step",
        NextStep => "Next step",
        ConditionsTitle => "Conditions",
        Product => "Product",
        Engine => "Engine",
        OperatingSystem => "Operating system",
        Viewport => "Viewport",
        DevicePixelRatio => "Device pixel ratio",
        Emulation => "Emulation",
        NetworkConditions => "Network",
        RealNetwork => "Real network (no throttling)",
        NoEmulation => "None",
        Spaces => "Spaces",
        Started => "Started",
        Stopped => "Stopped",
        StillRecording => "still recording when exported",
        ScenariosTitle => "Scenarios",
        StepsTitle => "Steps",
        ColSeq => "#",
        ColTime => "Time",
        ColAction => "Action",
        ColDetails => "Details",
        ColResult => "Result",
        ColDuration => "Duration",
        ColNavigation => "Navigation",
        ColFrame => "Frame",
        ColStatus => "Status",
        ColSeverity => "Severity",
        ColRule => "Rule",
        ColElement => "Element",
        ColSummary => "Summary",
        ColLevel => "Level",
        ColMessage => "Message",
        ColSource => "Source",
        ColUrl => "URL",
        ColMethod => "Method",
        ColError => "Error",
        ColType => "Type",
        ColScenario => "Scenario",
        ColAttempts => "Attempts",
        AssertionsTitle => "Assertions and visual diffs",
        Expected => "Expected",
        Actual => "Actual",
        DiffImage => "Difference",
        ActualImage => "Actual capture",
        FindingsTitle => "Findings",
        ConsoleTitle => "Console errors",
        NetworkTitle => "Network",
        TotalRequests => "Requests",
        ReceivedBytes => "Received",
        FramesTitle => "Frames",
        FrameCaption => "After step",
        CoverageTitle => "Coverage and limits",
        ProfileLabel => "Export profile",
        ProfileShare => "For sharing (redacted)",
        ProfileFull => "Full",
        VisualNotRedacted => {
            "Text is redacted, but images are not: frames and diffs show the page as it was. Review them before sharing and exclude any that show sensitive content."
        }
        HiddenSections => "Hidden sections",
        ExcludedItems => "Excluded attachments",
        AttachmentsHash => "Attachments hash",
        ManifestHash => "Manifest hash",
        GeneratedWith => "Generated with Nautaz Browser",
        Empty => "Nothing recorded.",
        StatusSkipped => "skipped",
        StatusPass => "pass",
        StatusFail => "fail",
        StatusReview => "needs review",
        StatusUnsupported => "unsupported",
        SeverityInfo => "info",
        TypeStep => "step",
        TypeAssertion => "assertion",
        TypeFinding => "finding",
        TypeConsole => "console",
        TypeNetwork => "network",
        TypeEvent => "event",
        TypeFrame => "frame",
        NoteEntriesDropped => "{n} timeline entries were not recorded (maxEntries reached).",
        NoteFramesDropped => "{n} frames were not captured.",
        NoteMissedEvents => "{n} page events left the bounded buffers before they were recorded.",
        NoteMissingAttachment => "{n} attachments were missing when the report was exported.",
        NoteNetworkTruncated => "The network list is bounded: {n} requests are not listed.",
        NoteFindingsTruncated => "{n} audit findings were not kept in the timeline.",
        NoteConsoleErrorsOnly => "Only console errors are part of the evidence timeline.",
        NoteVideosNotEmbedded => "Videos are never embedded or copied into the report.",
        NotePageHtmlNotKept => "Raw page HTML is never part of the report.",
        NoteOldSchema => "Exported from an older evidence format: some sections may be empty.",
        NoteSecretsRedacted => {
            "Typed text, known secrets, sensitive URL parameters and header values are redacted."
        }
        NoteFileNamesRedacted => "File names and local paths are redacted.",
        NoteAuditPartial => {
            "Audit checks are partial automated checks; WCAG conformance needs manual review."
        }
        RuleNameInteractive => "Interactive elements have an accessible name",
        RuleImgAlt => "Images have a text alternative",
        RuleFormLabel => "Form fields have a label",
        RuleOverflowDocument => "The page does not scroll sideways",
        RuleOverflowElement => "Elements stay inside the viewport",
        RuleContrastText => "Text contrast",
        SeverityCritical => "critical",
        SeveritySerious => "serious",
        SeverityModerate => "moderate",
        SeverityMinor => "minor",
        RedactionApplied => "Redaction applied: {n} values",
        BrandingAdjusted => "Brand colors adjusted to meet WCAG contrast: {n}.",
        Duration => "Duration",
        ChartsTitle => "Charts",
        ChartOutcome => "Outcome of the checks",
        ChartSeverity => "Open findings by severity",
        ChartRules => "Open findings by rule",
        ChartViewports => "Open findings by viewport",
        ChartTimeline => "Step timeline",
        ChartNetworkStatus => "Requests by status class",
        ChartNetworkType => "Requests by type",
        TableView => "Table view",
        Other => "Other",
        AxisMsFromStart => "ms from the start of the run",
        ColCount => "Count",
        ColShare => "Share",
        Contents => "Contents",
        A11yDisclaimer => {
            "Automated checks cover only part of WCAG 2.2. Items marked “needs review” need a person to decide (WCAG-EM); a clean result is not a conformance claim."
        }
        ColSpace => "Space",
        ColViewport => "Viewport",
        Help => "Help",
        FontNotice => "Manrope typeface, SIL Open Font License 1.1.",
        EventsInline => "Page events (navigation, dialogs, downloads…) appear between the steps.",
        NoAssertions => "No assertions were recorded.",
        NoFindings => "No audit findings were recorded.",
        NoConsole => "No console errors were recorded.",
        NoFailedRequests => "No failed requests.",
        NoFrames => "No frames were captured or all were excluded.",
        NoSteps => "No steps were recorded.",
        ReplayTitle => "Replay",
        ReplayIntro => {
            "Steps through the recorded events and frames at their recorded times. It only shows the evidence: it never touches the tested site or runs anything."
        }
        ReplayControls => "Replay controls",
        ReplayPlay => "Play",
        ReplayPause => "Pause",
        ReplayPrev => "Previous event",
        ReplayNext => "Next event",
        ReplaySpeed => "Speed",
        ReplayTime => "Time",
        ReplayNoFrame => "No frame recorded up to this event.",
        ReplayEmpty => "Nothing was recorded to replay.",
        CaseTitle => "Repeatable case",
        CaseIntro => {
            "This session promoted to a test, up to its first failure. Review the locators and expectations, supply the secrets and run it yourself: replaying this report and executing the case are distinct actions, and opening the report never runs it."
        }
        CaseSource => "Source commands",
        CaseNotes => "Steps to review",
        CaseFeature => "Gherkin scenario (.feature)",
        CasePlan => "Typed plan (JSON)",
        CaseRun => "Write the files and run the case",
        CaseNone => "No command of this session can be promoted to a case.",
        NoteSnapshotsDropped => "{n} page snapshots were not kept.",
        ReplayKeys => {
            "← and → move between steps; each step has a link (#paso-N) to open the report on it."
        }
        ReplayBefore => "Before",
        ReplayAfter => "After",
        ReplayNoBefore => "No frame before this event.",
        ReplayStepLink => "Link to this step",
        ReplayDetails => "Step details",
        TabPage => "Page",
        TabNetwork => "Network",
        TabConsole => "Console",
        PageText => "Visible text",
        PageAx => "Accessibility tree (controls)",
        PageFromStep => "The page as step #{n} left it (this event does not change the page).",
        PageCut => "Cut to the session limits.",
        PageNoRows => "No controls on the page.",
        PageOff => {
            "The session did not keep the page content: start the evidence with captureSnapshots:true."
        }
        PageNone => "No step before this event changed the page.",
        PageDropped => "The page content after this step was not kept:",
        PageFailed => "Could not read part of the page:",
        NetNone => "No request started during or after this step.",
        NetOff => "The network log is not part of this report (hidden or not recorded).",
        ConsoleNone => "No console errors after this step (the evidence keeps errors only).",
        ConsoleOff => "The console is not part of this report (hidden by the export options).",
        BeforeFirstStep => "This event happened before the first step.",
        LinkDuring => "during",
        CaseSpec => "Playwright test (.spec.ts)",
        CaseSpecIntro => {
            "The same case for @playwright/test: secrets come from NAUTAZ_SECRET_* and files from NAUTAZ_UPLOADS. Review it before running it."
        }
        CaseSpecOmitted => {
            "The Playwright file was left out: with it the page would exceed maxHtmlBytes. Write it with nautaz gherkin promote --format playwright."
        }
        Copy => "Copy",
        Copied => "Copied",
        ColReason => "Reason",
        StatusOmitted => "omitted",
        TimelineCapped => "The timeline shows the first {n} steps; the table lists all of them.",
        Locator => "Element",
        Missing => "missing",
        DiagnosticsTitle => "Diagnostics",
        DiagnosticsIntro => {
            "Lab data of this run, correlated by time: each request and console error is linked to the step that was running (or the last one before it). Network phases come from Resource Timing when a metrics call recorded it; otherwise a bar runs from start to end and the table says why."
        }
        WaterfallTitle => "Network waterfall",
        WaterfallCapped => {
            "The waterfall draws the first {n} requests; the table lists all of them."
        }
        PhaseConnection => "Connection (DNS, TCP, TLS)",
        PhaseWaiting => "Waiting (time to first byte)",
        PhaseDownload => "Download",
        PhaseTotal => "Start to end (no phases)",
        PhaseOpen => "Not finished",
        ColStep => "Step",
        ColStart => "Start",
        ColPhases => "Phases",
        CorrelationTitle => "Steps, requests and console errors",
        ColRequests => "Requests",
        ColConsoleErrors => "Console errors",
        NoCorrelation => "No step started requests or produced console errors.",
        LabTitle => "Lab metrics of this run",
        LabNote => {
            "Lab data, not field data: each metrics or trace call is one sample. Run three or more under the same conditions before comparing medians."
        }
        ColMetric => "Metric",
        ColSamples => "Samples",
        ColMedian => "Median",
        ColRange => "Min – max",
        ColNote => "Note",
        InsightsTitle => "Performance insights (last reading)",
        InsightsNote => {
            "Findings computed from this run's lab data, each with its measured evidence and, when the data gives it, an estimated saving. Not a Lighthouse score: Nautaz names causes, it does not grade the page 0–100."
        }
        NoInsightFindings => "No insight rule fired in the last reading.",
        AttributionTitle => "Where the time goes",
        ColSavings => "Estimated saving",
        ColHint => "What to do",
        ColEvidence => "Evidence",
        ColValue => "Value",
        PhaseLoadDelay => "load delay",
        PhaseLoadTime => "load",
        PhaseRenderDelay => "render delay",
        PhaseInputDelay => "input delay",
        PhaseProcessing => "processing",
        PhasePresentation => "presentation",
        ShiftCount => "{n} shifts",
        AnonymousFunction => "(anonymous)",
        InsightRuleLcpBreakdown => "LCP breakdown",
        InsightRuleRenderBlocking => "Render-blocking resources",
        InsightRuleDocumentLatency => "Document latency",
        InsightRuleImageDelivery => "Oversized image",
        InsightRuleClsCulprits => "Layout shift culprits",
        InsightRuleLongTasks => "Long tasks by script",
        InsightRuleThirdParties => "Third-party cost",
        InsightRuleCacheHeaders => "Short cache lifetime",
        HintLcpTtfb => InsightHint::LcpTtfb.en(),
        HintLcpLoadDelay => InsightHint::LcpLoadDelay.en(),
        HintLcpLoadTime => InsightHint::LcpLoadTime.en(),
        HintLcpRenderDelay => InsightHint::LcpRenderDelay.en(),
        HintRenderBlocking => InsightHint::RenderBlocking.en(),
        HintDocumentLatency => InsightHint::DocumentLatency.en(),
        HintImageDelivery => InsightHint::ImageDelivery.en(),
        HintClsCulprits => InsightHint::ClsCulprits.en(),
        HintLongTask => InsightHint::LongTask.en(),
        HintThirdParties => InsightHint::ThirdParties.en(),
        HintCacheHeaders => InsightHint::CacheHeaders.en(),
        CompareTitle => "Comparison with another run",
        CompareIntro => {
            "Base run {base} against this run {change}: the median of each run's samples and the difference. A metric without data on either side is marked partial, with the reason."
        }
        ColBase => "Base",
        ColThisRun => "This run",
        ColDifference => "Difference",
        ConditionsDiffer => {
            "The two runs were not under the same conditions ({list}): read the differences with care."
        }
        ConditionsUnknown => {
            "The base run does not record its conditions (an older export): it may not be comparable."
        }
        Partial => "partial",
        Compared => "compared",
        NoRequests => "No requests were recorded in this run.",
        LinkAfter => "after",
        ReasonNotMeasured => "not measured: no metrics call",
        ReasonNoTrace => "not measured: no trace was recorded",
        ReasonNotReported => "the browser did not report it",
        ReasonNoInteraction => "no interaction to measure",
        ReasonCrossOrigin => {
            "cross-origin response without Timing-Allow-Origin: the browser hides its phases"
        }
        ReasonNoResourceTiming => {
            "no Resource Timing entry for this request (made after the metrics call, or not exposed)"
        }
        ReasonNavigation => "navigation request: its time to first byte is the TTFB lab metric",
        ReasonMissingBoth => "no data in either run",
        ReasonMissingBase => "no data in the base run",
        ReasonMissingChange => "no data in this run",
        MetricTbt => "Total blocking time",
        MetricLongTasks => "Long tasks",
        MetricLayoutShifts => "Layout shifts",
        MetricLoad => "Load event",
        ColCell => "Matrix cell",
        ColReport => "Evidence report",
        OpenReport => "Open",
        AttemptN => "Attempt {n}",
        Flaky => "flaky (passed on a retry)",
        RetriesTitle => "Earlier attempts",
        FilterText => "Search",
    }
}

fn es(key: ReportKey) -> &'static str {
    use ReportKey::*;
    match key {
        ReportTitle => "Informe de evidencia de QA",
        RunLabel => "Ejecución",
        IssuedBy => "Emitido por",
        PreparedFor => "Preparado para",
        SkipToContent => "Ir al resumen",
        ReplayNote => {
            "Este informe solo muestra la evidencia registrada. Abrirlo nunca vuelve a ejecutar nada ni contacta con el sitio probado."
        }
        SummaryTitle => "Resumen",
        StepsCount => "Pasos",
        FailedSteps => "Fallidos",
        AssertionsCount => "Aserciones",
        AssertionsFailed => "Fallidas",
        FindingsCount => "Hallazgos",
        FindingsFailed => "Sin cumplir",
        ConsoleErrors => "Errores de consola",
        FailedRequests => "Peticiones fallidas",
        AttachmentsCount => "Adjuntos",
        FiltersTitle => "Filtros",
        FilterSpace => "Espacio",
        FilterSeverity => "Gravedad",
        FilterType => "Tipo",
        FilterAll => "Todos",
        Showing => "Filas visibles",
        PrevStep => "Paso anterior",
        NextStep => "Paso siguiente",
        ConditionsTitle => "Condiciones",
        Product => "Producto",
        Engine => "Motor",
        OperatingSystem => "Sistema operativo",
        Viewport => "Viewport",
        DevicePixelRatio => "Relación de píxeles",
        Emulation => "Emulación",
        NetworkConditions => "Red",
        RealNetwork => "Red real (sin limitar)",
        NoEmulation => "Ninguna",
        Spaces => "Espacios",
        Started => "Inicio",
        Stopped => "Fin",
        StillRecording => "seguía grabando al exportar",
        ScenariosTitle => "Escenarios",
        StepsTitle => "Pasos",
        ColSeq => "#",
        ColTime => "Tiempo",
        ColAction => "Acción",
        ColDetails => "Detalle",
        ColResult => "Resultado",
        ColDuration => "Duración",
        ColNavigation => "Navegación",
        ColFrame => "Captura",
        ColStatus => "Estado",
        ColSeverity => "Gravedad",
        ColRule => "Regla",
        ColElement => "Elemento",
        ColSummary => "Resumen",
        ColLevel => "Nivel",
        ColMessage => "Mensaje",
        ColSource => "Origen",
        ColUrl => "URL",
        ColMethod => "Método",
        ColError => "Error",
        ColType => "Tipo",
        ColScenario => "Escenario",
        ColAttempts => "Intentos",
        AssertionsTitle => "Aserciones y diferencias visuales",
        Expected => "Esperado",
        Actual => "Obtenido",
        DiffImage => "Diferencia",
        ActualImage => "Captura obtenida",
        FindingsTitle => "Hallazgos",
        ConsoleTitle => "Errores de consola",
        NetworkTitle => "Red",
        TotalRequests => "Peticiones",
        ReceivedBytes => "Recibido",
        FramesTitle => "Capturas",
        FrameCaption => "Tras el paso",
        CoverageTitle => "Cobertura y límites",
        ProfileLabel => "Perfil de exportación",
        ProfileShare => "Para compartir (redactado)",
        ProfileFull => "Completo",
        VisualNotRedacted => {
            "El texto está redactado, pero las imágenes no: las capturas y diferencias muestran la página tal como era. Revísalas antes de compartir y excluye las que muestren contenido sensible."
        }
        HiddenSections => "Secciones ocultas",
        ExcludedItems => "Adjuntos excluidos",
        AttachmentsHash => "Hash de los adjuntos",
        ManifestHash => "Hash del manifiesto",
        GeneratedWith => "Generado con Nautaz Browser",
        Empty => "No se registró nada.",
        StatusSkipped => "omitido",
        StatusPass => "cumple",
        StatusFail => "falla",
        StatusReview => "requiere revisión",
        StatusUnsupported => "no soportado",
        SeverityInfo => "información",
        TypeStep => "paso",
        TypeAssertion => "aserción",
        TypeFinding => "hallazgo",
        TypeConsole => "consola",
        TypeNetwork => "red",
        TypeEvent => "evento",
        TypeFrame => "captura",
        NoteEntriesDropped => {
            "{n} entradas de la línea de tiempo no se registraron (se alcanzó maxEntries)."
        }
        NoteFramesDropped => "{n} capturas no se tomaron.",
        NoteMissedEvents => {
            "{n} eventos de la página salieron de los búferes acotados antes de registrarse."
        }
        NoteMissingAttachment => "Faltaban {n} adjuntos al exportar el informe.",
        NoteNetworkTruncated => "La lista de red está acotada: {n} peticiones no aparecen.",
        NoteFindingsTruncated => {
            "{n} hallazgos de la auditoría no se guardaron en la línea de tiempo."
        }
        NoteConsoleErrorsOnly => "Solo los errores de consola forman parte de la línea de tiempo.",
        NoteVideosNotEmbedded => "Los vídeos nunca se incrustan ni se copian en el informe.",
        NotePageHtmlNotKept => "El HTML de la página nunca forma parte del informe.",
        NoteOldSchema => {
            "Exportado desde un formato de evidencia anterior: algunas secciones pueden estar vacías."
        }
        NoteSecretsRedacted => {
            "El texto escrito, los secretos conocidos, los parámetros sensibles de las URL y los valores de cabeceras están redactados."
        }
        NoteFileNamesRedacted => "Los nombres de archivo y las rutas locales están redactados.",
        NoteAuditPartial => {
            "La auditoría son comprobaciones automáticas parciales; la conformidad WCAG requiere revisión manual."
        }
        RuleNameInteractive => "Los elementos interactivos tienen nombre accesible",
        RuleImgAlt => "Las imágenes tienen alternativa textual",
        RuleFormLabel => "Los campos de formulario tienen etiqueta",
        RuleOverflowDocument => "La página no se desplaza en horizontal",
        RuleOverflowElement => "Los elementos quedan dentro del viewport",
        RuleContrastText => "Contraste del texto",
        SeverityCritical => "crítica",
        SeveritySerious => "grave",
        SeverityModerate => "moderada",
        SeverityMinor => "menor",
        RedactionApplied => "Redacción aplicada: {n} valores",
        BrandingAdjusted => "Colores de marca ajustados para cumplir el contraste WCAG: {n}.",
        Duration => "Duración",
        ChartsTitle => "Gráficos",
        ChartOutcome => "Resultado de las comprobaciones",
        ChartSeverity => "Hallazgos abiertos por gravedad",
        ChartRules => "Hallazgos abiertos por regla",
        ChartViewports => "Hallazgos abiertos por viewport",
        ChartTimeline => "Línea de tiempo de los pasos",
        ChartNetworkStatus => "Peticiones por clase de estado",
        ChartNetworkType => "Peticiones por tipo",
        TableView => "Ver como tabla",
        Other => "Otros",
        AxisMsFromStart => "ms desde el inicio de la ejecución",
        ColCount => "Cantidad",
        ColShare => "Proporción",
        Contents => "Contenido",
        A11yDisclaimer => {
            "Las comprobaciones automáticas cubren solo una parte de WCAG 2.2. Lo marcado como «requiere revisión» necesita que lo decida una persona (WCAG-EM); un resultado limpio no es una declaración de conformidad."
        }
        ColSpace => "Espacio",
        ColViewport => "Viewport",
        Help => "Ayuda",
        FontNotice => "Tipografía Manrope, SIL Open Font License 1.1.",
        EventsInline => {
            "Los eventos de la página (navegación, diálogos, descargas…) aparecen entre los pasos."
        }
        NoAssertions => "No se registraron aserciones.",
        NoFindings => "No se registraron hallazgos de auditoría.",
        NoConsole => "No se registraron errores de consola.",
        NoFailedRequests => "No hay peticiones fallidas.",
        NoFrames => "No se tomaron capturas o se excluyeron todas.",
        NoSteps => "No se registraron pasos.",
        ReplayTitle => "Reproducción",
        ReplayIntro => {
            "Recorre los eventos y capturas grabados en sus tiempos. Solo muestra la evidencia: nunca toca el sitio probado ni ejecuta nada."
        }
        ReplayControls => "Controles de la reproducción",
        ReplayPlay => "Reproducir",
        ReplayPause => "Pausa",
        ReplayPrev => "Evento anterior",
        ReplayNext => "Evento siguiente",
        ReplaySpeed => "Velocidad",
        ReplayTime => "Tiempo",
        ReplayNoFrame => "No hay captura grabada hasta este evento.",
        ReplayEmpty => "No se grabó nada que reproducir.",
        CaseTitle => "Caso repetible",
        CaseIntro => {
            "Esta sesión convertida en prueba, hasta su primer fallo. Revisa los localizadores y las expectativas, da los secretos y ejecútala tú: reproducir este informe y ejecutar el caso son acciones distintas, y abrir el informe nunca lo ejecuta."
        }
        CaseSource => "Comandos de origen",
        CaseNotes => "Pasos para revisar",
        CaseFeature => "Escenario Gherkin (.feature)",
        CasePlan => "Plan tipado (JSON)",
        CaseRun => "Escribir los archivos y ejecutar el caso",
        CaseNone => "Ningún comando de esta sesión se puede convertir en caso.",
        NoteSnapshotsDropped => "{n} instantáneas de la página no se guardaron.",
        ReplayKeys => {
            "← y → pasan de un paso a otro; cada paso tiene un enlace (#paso-N) para abrir el informe en él."
        }
        ReplayBefore => "Antes",
        ReplayAfter => "Después",
        ReplayNoBefore => "No hay captura anterior a este evento.",
        ReplayStepLink => "Enlace a este paso",
        ReplayDetails => "Detalles del paso",
        TabPage => "Página",
        TabNetwork => "Red",
        TabConsole => "Consola",
        PageText => "Texto visible",
        PageAx => "Árbol de accesibilidad (controles)",
        PageFromStep => "La página como la dejó el paso #{n} (este evento no cambia la página).",
        PageCut => "Recortado a los límites de la sesión.",
        PageNoRows => "No hay controles en la página.",
        PageOff => {
            "La sesión no guardó el contenido de la página: inicia la evidencia con captureSnapshots:true."
        }
        PageNone => "Ningún paso anterior a este evento cambió la página.",
        PageDropped => "El contenido de la página tras este paso no se guardó:",
        PageFailed => "No se pudo leer parte de la página:",
        NetNone => "Ninguna petición empezó durante este paso ni después de él.",
        NetOff => "El registro de red no forma parte de este informe (oculto o no grabado).",
        ConsoleNone => {
            "No hay errores de consola tras este paso (la evidencia solo guarda errores)."
        }
        ConsoleOff => {
            "La consola no forma parte de este informe (oculta por las opciones de exportación)."
        }
        BeforeFirstStep => "Este evento ocurrió antes del primer paso.",
        LinkDuring => "durante",
        CaseSpec => "Prueba de Playwright (.spec.ts)",
        CaseSpecIntro => {
            "El mismo caso para @playwright/test: los secretos salen de NAUTAZ_SECRET_* y los archivos de NAUTAZ_UPLOADS. Revísalo antes de ejecutarlo."
        }
        CaseSpecOmitted => {
            "El archivo de Playwright se omitió: con él la página superaría maxHtmlBytes. Escríbelo con nautaz gherkin promote --format playwright."
        }
        Copy => "Copiar",
        Copied => "Copiado",
        ColReason => "Motivo",
        StatusOmitted => "omitido",
        TimelineCapped => {
            "La línea de tiempo muestra los primeros {n} pasos; la tabla los lista todos."
        }
        Locator => "Elemento",
        Missing => "falta",
        DiagnosticsTitle => "Diagnóstico",
        DiagnosticsIntro => {
            "Datos de laboratorio de esta ejecución, correlacionados por tiempo: cada petición y cada error de consola se liga al paso que estaba en curso (o al último anterior). Las fases de red vienen de Resource Timing cuando una llamada a metrics lo registró; si no, la barra va del inicio al fin y la tabla dice por qué."
        }
        WaterfallTitle => "Cascada de red",
        WaterfallCapped => {
            "La cascada dibuja las primeras {n} peticiones; la tabla las lista todas."
        }
        PhaseConnection => "Conexión (DNS, TCP, TLS)",
        PhaseWaiting => "Espera (hasta el primer byte)",
        PhaseDownload => "Descarga",
        PhaseTotal => "Inicio a fin (sin fases)",
        PhaseOpen => "Sin terminar",
        ColStep => "Paso",
        ColStart => "Inicio",
        ColPhases => "Fases",
        CorrelationTitle => "Pasos, peticiones y errores de consola",
        ColRequests => "Peticiones",
        ColConsoleErrors => "Errores de consola",
        NoCorrelation => "Ningún paso inició peticiones ni produjo errores de consola.",
        LabTitle => "Métricas de laboratorio de esta ejecución",
        LabNote => {
            "Datos de laboratorio, no de campo: cada llamada a metrics o trace es una muestra. Ejecuta tres o más en las mismas condiciones antes de comparar medianas."
        }
        ColMetric => "Métrica",
        ColSamples => "Muestras",
        ColMedian => "Mediana",
        ColRange => "Mín. – máx.",
        ColNote => "Nota",
        InsightsTitle => "Insights de rendimiento (última lectura)",
        InsightsNote => {
            "Hallazgos calculados con los datos de laboratorio de esta ejecución, cada uno con su evidencia medida y, cuando los datos lo permiten, un ahorro estimado. No es una nota de Lighthouse: Nautaz señala causas, no puntúa la página de 0 a 100."
        }
        NoInsightFindings => "Ninguna regla de insights saltó en la última lectura.",
        AttributionTitle => "Dónde se va el tiempo",
        ColSavings => "Ahorro estimado",
        ColHint => "Qué hacer",
        ColEvidence => "Evidencia",
        ColValue => "Valor",
        PhaseLoadDelay => "retraso de carga",
        PhaseLoadTime => "carga",
        PhaseRenderDelay => "retraso de render",
        PhaseInputDelay => "retraso de entrada",
        PhaseProcessing => "procesamiento",
        PhasePresentation => "presentación",
        ShiftCount => "{n} desplazamientos",
        AnonymousFunction => "(anónima)",
        InsightRuleLcpBreakdown => "Desglose del LCP",
        InsightRuleRenderBlocking => "Recursos que bloquean el render",
        InsightRuleDocumentLatency => "Latencia del documento",
        InsightRuleImageDelivery => "Imagen mayor que su caja",
        InsightRuleClsCulprits => "Elementos que desplazan el contenido",
        InsightRuleLongTasks => "Tareas largas por script",
        InsightRuleThirdParties => "Coste de terceros",
        InsightRuleCacheHeaders => "Caché corta en recursos estáticos",
        HintLcpTtfb => {
            "Casi todo el LCP es esperar al documento: acelera la respuesta del servidor, cachea el HTML o quita redirecciones."
        }
        HintLcpLoadDelay => {
            "El recurso del LCP empieza tarde: hazlo visible en el HTML, precárgalo o dale fetchpriority=\"high\", y no lo cargues en diferido."
        }
        HintLcpLoadTime => {
            "El recurso del LCP tarda en descargarse: sirve una imagen más pequeña o mejor comprimida (tamaños adaptables, AVIF/WebP) desde un origen más cercano."
        }
        HintLcpRenderDelay => {
            "El elemento del LCP se pinta tarde tras su recurso: reduce el CSS y los scripts que bloquean el render y las tareas largas del hilo principal."
        }
        HintRenderBlocking => {
            "Este recurso bloquea el primer pintado: incrusta el CSS crítico y carga el resto con media/preload, o añade async/defer al script."
        }
        HintDocumentLatency => {
            "El documento llega tarde: evita redirecciones, cachea o acelera la respuesta del servidor y comprime el HTML (gzip/br)."
        }
        HintImageDelivery => {
            "La imagen es mayor que su caja: sirve un tamaño cercano al mostrado (srcset/sizes) en un formato moderno."
        }
        HintClsCulprits => {
            "Este elemento se mueve después de mostrarse: resérvale el espacio (width/height, aspect-ratio, min-height) y no insertes contenido encima."
        }
        HintLongTask => {
            "Este script mantiene ocupado el hilo principal: divide el trabajo (cede con scheduler.yield/setTimeout), aplázalo o pásalo a un worker."
        }
        HintThirdParties => {
            "Un tercero cuesta bytes y tiempo del hilo principal: cárgalo cuando la página ya sea interactiva, usa una fachada o quítalo."
        }
        HintCacheHeaders => {
            "Este archivo estático se vuelve a descargar en la próxima visita: sírvelo con un Cache-Control max-age largo (y un nombre de archivo versionado)."
        }
        CompareTitle => "Comparación con otra ejecución",
        CompareIntro => {
            "Ejecución base {base} frente a esta {change}: la mediana de las muestras de cada una y la diferencia. Una métrica sin datos en alguno de los lados queda como parcial, con el motivo."
        }
        ColBase => "Base",
        ColThisRun => "Esta ejecución",
        ColDifference => "Diferencia",
        ConditionsDiffer => {
            "Las dos ejecuciones no tuvieron las mismas condiciones ({list}): lee las diferencias con cuidado."
        }
        ConditionsUnknown => {
            "La ejecución base no guarda sus condiciones (una exportación anterior): puede no ser comparable."
        }
        Partial => "parcial",
        Compared => "comparada",
        NoRequests => "No se registraron peticiones en esta ejecución.",
        LinkAfter => "después de",
        ReasonNotMeasured => "sin medir: ninguna llamada a metrics",
        ReasonNoTrace => "sin medir: no se grabó ninguna traza",
        ReasonNotReported => "el navegador no lo informó",
        ReasonNoInteraction => "no hubo interacción que medir",
        ReasonCrossOrigin => {
            "respuesta de otro origen sin Timing-Allow-Origin: el navegador oculta sus fases"
        }
        ReasonNoResourceTiming => {
            "sin entrada de Resource Timing para esta petición (posterior a la llamada a metrics o no expuesta)"
        }
        ReasonNavigation => {
            "petición de navegación: su tiempo hasta el primer byte es la métrica TTFB"
        }
        ReasonMissingBoth => "sin datos en ninguna de las dos",
        ReasonMissingBase => "sin datos en la ejecución base",
        ReasonMissingChange => "sin datos en esta ejecución",
        MetricTbt => "Tiempo total de bloqueo",
        MetricLongTasks => "Tareas largas",
        MetricLayoutShifts => "Desplazamientos de diseño",
        MetricLoad => "Evento load",
        ColCell => "Celda de la matriz",
        ColReport => "Informe de evidencia",
        OpenReport => "Abrir",
        AttemptN => "Intento {n}",
        Flaky => "intermitente (pasó al reintentar)",
        RetriesTitle => "Intentos anteriores",
        FilterText => "Buscar",
    }
}

/// Label of a report status (`pass|fail|review|unsupported|skipped`).
pub fn report_status_label(locale: ReportLocale, status: &str) -> &'static str {
    locale.text(match status {
        "pass" => ReportKey::StatusPass,
        "fail" => ReportKey::StatusFail,
        "review" => ReportKey::StatusReview,
        "skipped" => ReportKey::StatusSkipped,
        "omitted" => ReportKey::StatusOmitted,
        _ => ReportKey::StatusUnsupported,
    })
}

/// Label of a severity (`critical|serious|moderate|minor|info`).
pub fn report_severity_label(locale: ReportLocale, severity: &str) -> &'static str {
    locale.text(match severity {
        "critical" => ReportKey::SeverityCritical,
        "serious" => ReportKey::SeveritySerious,
        "moderate" => ReportKey::SeverityModerate,
        "minor" => ReportKey::SeverityMinor,
        _ => ReportKey::SeverityInfo,
    })
}

/// Label of a row type (the `type` filter).
pub fn report_type_label(locale: ReportLocale, kind: &str) -> &'static str {
    locale.text(match kind {
        "step" => ReportKey::TypeStep,
        "assertion" => ReportKey::TypeAssertion,
        "finding" => ReportKey::TypeFinding,
        "console" => ReportKey::TypeConsole,
        "network" => ReportKey::TypeNetwork,
        "frame" => ReportKey::TypeFrame,
        _ => ReportKey::TypeEvent,
    })
}

/// Text of a coverage note code with its count; unknown codes are shown as they are.
pub fn report_note_text(locale: ReportLocale, code: &str, count: u64) -> String {
    let key = match code {
        "entriesDropped" => ReportKey::NoteEntriesDropped,
        "framesDropped" => ReportKey::NoteFramesDropped,
        "snapshotsDropped" => ReportKey::NoteSnapshotsDropped,
        "missedEvents" => ReportKey::NoteMissedEvents,
        "missingAttachment" => ReportKey::NoteMissingAttachment,
        "networkTruncated" => ReportKey::NoteNetworkTruncated,
        "findingsTruncated" => ReportKey::NoteFindingsTruncated,
        "consoleErrorsOnly" => ReportKey::NoteConsoleErrorsOnly,
        "videosNotEmbedded" => ReportKey::NoteVideosNotEmbedded,
        "pageHtmlNotKept" => ReportKey::NotePageHtmlNotKept,
        "oldSchema" => ReportKey::NoteOldSchema,
        "secretsRedacted" => ReportKey::NoteSecretsRedacted,
        "fileNamesRedacted" => ReportKey::NoteFileNamesRedacted,
        "auditPartial" => ReportKey::A11yDisclaimer,
        "visualContentNotRedacted" => ReportKey::VisualNotRedacted,
        other => return other.to_string(),
    };
    locale.text(key).replace("{n}", &locale.int(count))
}

/// Translated label of a rule of the local audit inventory (spec 043); `None` for other
/// rule ids, which are shown as they are.
pub fn report_rule_label(locale: ReportLocale, rule_id: &str) -> Option<&'static str> {
    let key = match rule_id {
        "name.interactive" => ReportKey::RuleNameInteractive,
        "img.alt" => ReportKey::RuleImgAlt,
        "form.label" => ReportKey::RuleFormLabel,
        "overflow.document" => ReportKey::RuleOverflowDocument,
        "overflow.element" => ReportKey::RuleOverflowElement,
        "contrast.text" => ReportKey::RuleContrastText,
        _ => return None,
    };
    Some(locale.text(key))
}

/// Spec 051: translated title of an insights rule; `None` for other ids (shown as they are).
pub fn report_insight_rule_label(locale: ReportLocale, rule: &str) -> Option<&'static str> {
    let key = match rule {
        "lcpBreakdown" => ReportKey::InsightRuleLcpBreakdown,
        "renderBlocking" => ReportKey::InsightRuleRenderBlocking,
        "documentLatency" => ReportKey::InsightRuleDocumentLatency,
        "imageDelivery" => ReportKey::InsightRuleImageDelivery,
        "clsCulprits" => ReportKey::InsightRuleClsCulprits,
        "longTaskAttribution" => ReportKey::InsightRuleLongTasks,
        "thirdParties" => ReportKey::InsightRuleThirdParties,
        "cacheHeaders" => ReportKey::InsightRuleCacheHeaders,
        _ => return None,
    };
    Some(locale.text(key))
}

/// Spec 051: the hint of an insights finding in the report language, keyed by its rule
/// (and LCP phase); `None` for an unknown rule, whose engine hint is shown as it is.
pub fn report_insight_hint(
    locale: ReportLocale,
    finding: &serde_json::Value,
) -> Option<&'static str> {
    let hint = insight_hint(
        finding["rule"].as_str()?,
        finding["evidence"]["dominantPhase"].as_str(),
    )?;
    let key = match hint {
        InsightHint::LcpTtfb => ReportKey::HintLcpTtfb,
        InsightHint::LcpLoadDelay => ReportKey::HintLcpLoadDelay,
        InsightHint::LcpLoadTime => ReportKey::HintLcpLoadTime,
        InsightHint::LcpRenderDelay => ReportKey::HintLcpRenderDelay,
        InsightHint::RenderBlocking => ReportKey::HintRenderBlocking,
        InsightHint::DocumentLatency => ReportKey::HintDocumentLatency,
        InsightHint::ImageDelivery => ReportKey::HintImageDelivery,
        InsightHint::ClsCulprits => ReportKey::HintClsCulprits,
        InsightHint::LongTask => ReportKey::HintLongTask,
        InsightHint::ThirdParties => ReportKey::HintThirdParties,
        InsightHint::CacheHeaders => ReportKey::HintCacheHeaders,
    };
    Some(locale.text(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e01_every_key_is_non_empty_in_both_locales() {
        for locale in ReportLocale::ALL {
            for key in ReportKey::ALL {
                assert!(!locale.text(*key).trim().is_empty(), "{locale:?} {key:?}");
            }
        }
        // Count placeholders survive translation.
        for key in ReportKey::ALL {
            let en = ReportLocale::En.text(*key).contains("{n}");
            let es = ReportLocale::Es.text(*key).contains("{n}");
            assert_eq!(en, es, "{key:?}");
        }
    }

    #[test]
    fn e01_template_names_and_labels() {
        assert_eq!(ReportKey::ReportTitle.snake_name(), "report_title");
        assert_eq!(ReportKey::from_snake("col_seq"), Some(ReportKey::ColSeq));
        assert_eq!(ReportKey::from_snake("nope"), None);
        assert_eq!(
            report_status_label(ReportLocale::Es, "review"),
            "requiere revisión"
        );
        assert_eq!(report_severity_label(ReportLocale::Es, "serious"), "grave");
        assert_eq!(
            report_note_text(ReportLocale::En, "framesDropped", 1200),
            "1,200 frames were not captured."
        );
        assert_eq!(
            report_note_text(ReportLocale::En, "futureCode", 0),
            "futureCode"
        );
    }

    #[test]
    fn e01_locale_parse_default_and_codes() {
        assert_eq!(ReportLocale::default(), ReportLocale::En);
        assert_eq!(ReportLocale::parse("es").unwrap(), ReportLocale::Es);
        assert_eq!(
            ReportLocale::parse("fr").unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(ReportLocale::Es.code(), "es");
    }

    #[test]
    fn e01_numbers_and_dates_are_deterministic_per_locale() {
        assert_eq!(ReportLocale::En.int(1_234_567), "1,234,567");
        assert_eq!(ReportLocale::Es.int(1_234_567), "1.234.567");
        assert_eq!(ReportLocale::En.int(999), "999");
        assert_eq!(ReportLocale::En.bytes(1536), "1.5 KiB");
        assert_eq!(ReportLocale::Es.bytes(1536), "1,5 KiB");
        assert_eq!(ReportLocale::Es.bytes(20 * 1024 * 1024), "20,0 MiB");
        assert_eq!(ReportLocale::En.ms(12_000), "12,000 ms");
        // 2026-12-08T10:15:03Z
        let at = 1_796_724_903_000;
        assert_eq!(ReportLocale::En.datetime(at), "2026-12-08 10:15:03 UTC");
        assert_eq!(ReportLocale::Es.datetime(at), "08/12/2026 10:15:03 UTC");
        assert_eq!(ReportLocale::En.datetime(0), "");
    }

    #[test]
    fn e01_audit_rule_labels_are_translated_and_unknown_rules_pass_through() {
        for rule in AUDIT_RULES {
            assert!(
                report_rule_label(ReportLocale::Es, rule.id).is_some(),
                "{}",
                rule.id
            );
        }
        assert_eq!(report_rule_label(ReportLocale::En, "align.edges"), None);
    }

    #[test]
    fn s051_insight_hints_and_titles_are_translated_by_rule() {
        let finding = serde_json::json!({"rule": "lcpBreakdown", "hint": "x",
            "evidence": {"dominantPhase": "loadTime"}});
        assert_eq!(
            report_insight_hint(ReportLocale::En, &finding),
            Some(InsightHint::LcpLoadTime.en())
        );
        assert!(
            report_insight_hint(ReportLocale::Es, &finding)
                .unwrap()
                .starts_with("El recurso del LCP tarda")
        );
        assert_eq!(
            report_insight_hint(ReportLocale::Es, &serde_json::json!({"rule": "future"})),
            None
        );
        assert_eq!(
            report_insight_rule_label(ReportLocale::Es, "cacheHeaders"),
            Some("Caché corta en recursos estáticos")
        );
        assert_eq!(report_insight_rule_label(ReportLocale::Es, "future"), None);
        assert_eq!(
            ReportLocale::Es.text(ReportKey::AnonymousFunction),
            "(anónima)"
        );
    }
}
