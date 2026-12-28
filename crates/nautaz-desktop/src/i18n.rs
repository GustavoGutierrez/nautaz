//! Tiny, dependency-free i18n for the Nautaz frame (never for page content).
//!
//! Every string is an arm of an exhaustive `match` per locale: adding a `Key`
//! without translating it in both `es` and `en` fails to compile.
//! The names `Nautaz` and `Browser` are not keys on purpose. Spec 012 removed the
//! tagline from the main screen; the descriptor stays in the settings modal.

/// UI language of the Nautaz frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    Es,
    En,
}

impl Locale {
    pub const ALL: [Locale; 2] = [Locale::Es, Locale::En];

    /// Short code shown in the language selector and stored in settings.
    pub fn code(self) -> &'static str {
        match self {
            Locale::Es => "es",
            Locale::En => "en",
        }
    }

    /// Maps a POSIX/BCP 47 locale (`es_ES.UTF-8`, `en-US`, `es@euro`) to a
    /// supported UI language. Unknown or unsupported languages are `None`.
    pub fn from_tag(tag: &str) -> Option<Locale> {
        let language = tag
            .split(['_', '-', '.', '@'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match language.as_str() {
            "es" => Some(Locale::Es),
            "en" => Some(Locale::En),
            _ => None,
        }
    }
}

/// System UI language from the environment, read through `get`.
///
/// Order: the first non-empty of `LC_ALL`, `LC_MESSAGES`, `LANG`; if none is
/// set, the first entry of `LANGUAGE`. `es*` is Spanish, `en*` English and
/// anything else (including `C`/`POSIX`) Spanish. Windows and macOS rarely set
/// these variables, so they fall back to Spanish unless one is present.
pub fn system_locale(get: impl Fn(&str) -> Option<String>) -> Locale {
    let non_empty = |name: &str| get(name).filter(|value| !value.trim().is_empty());
    let tag = non_empty("LC_ALL")
        .or_else(|| non_empty("LC_MESSAGES"))
        .or_else(|| non_empty("LANG"))
        .or_else(|| {
            non_empty("LANGUAGE").and_then(|list| {
                list.split(':')
                    .map(str::trim)
                    .find(|entry| !entry.is_empty())
                    .map(str::to_owned)
            })
        });
    tag.as_deref()
        .and_then(Locale::from_tag)
        .unwrap_or(Locale::Es)
}

/// Every translatable frame string. `{n}` is replaced by [`tr_n`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Descriptor,
    Workspaces,
    ActiveSpacesOne,
    ActiveSpacesMany,
    SpaceTitle,
    EmptyTitle,
    EmptyBody,
    NoFrame,
    EngineStill,
    EngineNoPicture,
    EngineNoTools,
    EngineMenuNote,
    NoUrl,
    AgentCursor,
    PhaseCreated,
    PhaseLoading,
    PhaseLoaded,
    PhaseFailed,
    PhaseCrashed,
    PhaseClosing,
    PhaseClosed,
    ThemeSystem,
    ThemeLight,
    ThemeDark,
    ThemeTooltip,
    ThemeForced,
    ThemeForcedTooltip,
    LanguageTooltip,
    LanguageSpanish,
    LanguageEnglish,
    LanguageSystemShort,
    LanguageSystemSpanish,
    LanguageSystemEnglish,
    RestoreTooltip,
    BackgroundRunning,
    Recording,
    MemoryNotAvailable,
    MemoryShared,
    MemoryStale,
    MemoryScope,
    MemorySharedWith,
    MemoryMetricPss,
    MemoryMetricRss,
    MemoryMetricMixed,
    MemoryMeasuredAgo,
    MemoryStaleNote,
    MemoryLastMeasured,
    MemoryReasonNotMeasured,
    MemoryReasonUnsupported,
    MemoryReasonNoProcess,
    AppMemory,
    AppMemoryNotAvailable,
    AppMemoryTooltip,
    AppMemoryUnattributed,
    MemoryTypeBrowser,
    MemoryTypeRenderer,
    MemoryTypeGpu,
    MemoryTypeUtility,
    MemoryTypeZygote,
    MemoryTypeOther,
    MonitorMenuTitle,
    MonitorCursor,
    MonitorPrimary,
    MonitorPrimaryChoice,
    MonitorTooltip,
    MonitorOverride,
    MonitorMissing,
    BreadcrumbOverview,
    BreadcrumbFocus,
    ObserveOnly,
    ObserveOnlyTooltip,
    ControlSocket,
    ControlSocketTooltip,
    ControlStdin,
    ControlStdinTooltip,
    ControlNone,
    ControlNoneTooltip,
    Settings,
    SettingsTheme,
    SettingsLanguage,
    SpacesHeading,
    CollapseSidebar,
    ExpandSidebar,
    FilterHint,
    FilterEmpty,
    Resources,
    SidebarSplitter,
    AgentTooltip,
    SelectTooltip,
    Overview,
    OverviewTooltip,
    Focus,
    FocusTooltip,
    FocusNeedsSelection,
    Distribution,
    DistributionAuto,
    DistributionGrid,
    DistributionMixed,
    DistributionTooltip,
    FitView,
    FitTooltip,
    ActualSize,
    ActualSizeTooltip,
    ViewScale,
    PageNoPage,
    ViewportMobile,
    EmulationMobile,
    ViewportMobileTooltip,
    EmulationMobileTooltip,
    FocusSpace,
    SpaceMenu,
    CopyUrl,
    CopyId,
    CopyUrlTooltip,
    BrowserViewport,
    BrowserViewportNote,
    SpaceIdLabel,
    MemoryHeading,
    ColumnSplitter,
    RowSplitter,
    SideSplitter,
    AgentsOne,
    AgentsMany,
    AgentsTooltip,
    MemoryUpdated,
    SpacesOne,
    SpacesMany,
    SecuritySecure,
    SecurityCertificate,
    SecurityMixed,
    SecurityNotSecureHttps,
    SecurityInsecure,
    SecurityInsecureTooltip,
    SecurityLocal,
    SecurityNeutral,
    Inspector,
    InspectorTooltip,
    InspectorClose,
    InspectorCollapse,
    InspectorExpand,
    InspectorSplitter,
    InspectorNoSelection,
    InspectorInspecting,
    TabConsole,
    TabNetwork,
    TabActivity,
    TabDetails,
    TabTooltip,
    OpenConsole,
    ConsoleFilterHint,
    LevelAll,
    LevelErrors,
    LevelWarnings,
    LevelError,
    LevelWarning,
    LevelInfo,
    LevelLog,
    LevelDebug,
    LevelChipTooltip,
    ConsoleClearView,
    ConsoleClearTooltip,
    ConsoleRestoreView,
    CopyVisible,
    CopyVisibleTooltip,
    CopyEntry,
    ConsoleEmpty,
    FilterNoMatch,
    ConsoleCapture,
    DroppedOld,
    HiddenByClear,
    JumpLatest,
    Truncated,
    NetworkFilterHint,
    NetworkFailedOnly,
    NetworkFailedTooltip,
    NetworkSource,
    NetworkPending,
    NetworkEmpty,
    NetworkFailedLabel,
    ColMethod,
    ColStatus,
    ColType,
    ColUrl,
    ColSize,
    ColTime,
    ColWhen,
    ColLevel,
    ColMessage,
    ColOrigin,
    ColKind,
    ColEvent,
    ActivityFilterHint,
    ActivitySource,
    ActivityEmpty,
    KindCommand,
    KindNavigation,
    KindDialog,
    KindPopup,
    KindDownload,
    KindFileChooser,
    KindConsent,
    ChannelSocket,
    ChannelStdin,
    ChannelWindow,
    ChannelGroup,
    NavStart,
    NavCommit,
    NavFinish,
    NavFail,
    OutcomeOk,
    OutcomeError,
    DetailId,
    DetailUrl,
    DetailTitle,
    DetailState,
    DetailSecurity,
    DetailSecurityUnknown,
    DetailViewport,
    DetailScale,
    DetailScaleNote,
    DetailScaleUnknown,
    DetailMemory,
    DetailLease,
    DetailLeaseNone,
    DetailLeaseExpires,
    DetailEmulation,
    DetailEmulationNone,
    DetailPolicies,
    DetailRecording,
    DetailRecordingOff,
    DetailProfile,
    ProfileTemporary,
    ProfilePersistent,
    DetailOpener,
    DetailNavigation,
    DetailDialog,
    CopyValue,
    ShortcutsHeading,
    PanelTooltip,
    TabSeo,
    TabPerformance,
    FilesCount,
    ActivityTruncated,
    Refresh,
    RefreshTooltip,
    SeoSourceBadge,
    LabBadge,
    ReadAgo,
    InsightsWaiting,
    LabHeading,
    LabNote,
    InsightsHeading,
    InsightsNote,
    InsightsNone,
    InsightsMore,
    AttributionHeading,
    InsightSaves,
    ShiftsCount,
    ShiftsOne,
    PhaseLoadDelay,
    PhaseLoadTime,
    PhaseRenderDelay,
    PhaseInputDelay,
    PhaseProcessing,
    PhasePresentation,
    RuleLcpBreakdown,
    RuleRenderBlocking,
    RuleDocumentLatency,
    RuleImageDelivery,
    RuleClsCulprits,
    RuleLongTasks,
    RuleThirdParties,
    RuleCacheHeaders,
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
    FieldHeading,
    FieldNoKey,
    FieldInternal,
    FieldAsk,
    FieldAskTooltip,
    FieldPending,
    FieldNote,
    NotAvailable,
    SeoSummary,
    CharsCount,
    SeoTitle,
    SeoMissingTitle,
    SeoDescription,
    SeoMissingDescription,
    SeoCanonical,
    SeoMissingCanonical,
    SeoIndexable,
    SeoNotIndexable,
    SeoIndexing,
    SeoNoHeader,
    SeoLanguage,
    SeoMissingLang,
    SeoAlternates,
    SeoNoXDefault,
    SeoNone,
    SeoSocial,
    SeoNoSocial,
    SeoJsonLd,
    SeoInvalid,
    SeoNoType,
    SeoHeadings,
    SeoEmptyHeading,
    SeoOutlineTruncated,
    SeoImages,
    SeoImagesValue,
    SeoIssues,
    SeoHeuristicNote,
    SeoNoIssues,
    RatingGood,
    RatingNeedsImprovement,
    RatingPoor,
    VitalLcp,
    VitalCls,
    VitalInp,
    VitalFcp,
    VitalTtfb,
    ReasonNoInteraction,
    ReasonNotReported,
    ReasonNoFieldData,
    CoreVital,
    Diagnostic,
    ThresholdsTooltip,
    PerfNavigation,
    PerfNavigationType,
    PerfHeap,
    PerfHeapUsed,
    PerfHeapNote,
    PerfResources,
    PerfResourcesTotal,
    PerfRequests,
    PerfErrors,
    PerfResourcesNote,
    PrefsTitle,
    PrefsClose,
    PrefsAppearance,
    PrefsThemeTooltip,
    PrefsWindow,
    PrefsView,
    PrefsSidebarCollapsed,
    PrefsCursorHint,
    PrefsPrimaryBadge,
    PrefsNextLaunch,
    PrefsMoveNow,
    PrefsMoveNowTooltip,
    ShortcutInspector,
    ShortcutTabs,
    ShortcutSidebar,
    ShortcutFocus,
    ShortcutEscape,
    ShortcutSpaces,
    ShortcutTab,
    ShortcutArrows,
    ShortcutPages,
    // Spec 015: Canopy design tools and the About modal.
    CanopyGrid,
    CanopyPageRulers,
    CanopyXray,
    CanopyBreakpoints,
    CanopyRulers,
    CanopyDrawings,
    CanopyMarks,
    CanopyReference,
    CanopyIndicator,
    CanopyIndicatorTooltip,
    CanopyMenuHeading,
    CanopyContentHeading,
    CanopyContentEmpty,
    CanopyClear,
    CanopyClearTooltip,
    CanopyErrorLease,
    CanopyErrorUnavailable,
    CanopyErrorGeneric,
    AboutTitle,
    AboutOpen,
    AboutClose,
    AboutVersion,
    AboutIncludes,
    AboutAuthor,
    CanopyTagline,
    MitLicense,
    InstallInChrome,
    InstallInChromeTooltip,
    OpenLinkFailed,
    // Spec 018: imported sessions in the window.
    SessionMenuHeading,
    SessionMenuNote,
    SessionSource,
    SessionDefaultOption,
    SessionDefaultMark,
    SessionLastUsedMark,
    SessionLoadingSources,
    SessionNoSources,
    SessionDomains,
    SessionDomainsHint,
    SessionAllDomains,
    SessionAllDomainsWarning,
    SessionSignoutWarning,
    SessionConfirm,
    SessionIncludeSession,
    SessionConnect,
    SessionConnecting,
    SessionBlockedNoSource,
    SessionBlockedNoDomains,
    SessionBlockedInvalid,
    SessionBlockedTooMany,
    SessionBlockedConfirm,
    SessionConnected,
    SessionNone,
    SessionDisconnect,
    SessionDisconnectTooltip,
    SessionImportUnverified,
    SessionImportUnsupported,
    SessionImportPreview,
    SessionOpenQaProfiles,
    SessionAllDomainsShort,
    SessionCookiesOne,
    SessionCookiesMany,
    SessionChipMany,
    SessionChipTooltip,
    /// Spec 026: panel badge while the space has active `route` rules.
    SimulatedNetwork,
    SimulatedNetworkTooltip,
    SessionCustomDir,
    SessionImported,
    SessionErrorKeyring,
    SessionErrorSourceNotFound,
    SessionErrorProfileNotFound,
    SessionErrorLimit,
    SessionErrorNoSource,
    SessionErrorDb,
    SessionErrorUnsupported,
    SessionErrorLease,
    SessionErrorGeneric,
    PrefsCookieDefault,
    PrefsCookieAuto,
    PrefsCookieAutoHint,
    PrefsCookieEffective,
    PrefsCookieOverride,
    PrefsCookieNone,
    SessionViaAuto,
    SessionViaStateFile,
    SessionViaConfig,
    SessionViaExplicit,
    SessionSensitiveHeading,
    SessionCategoryGoogle,
    SessionCategoryMicrosoft,
    SessionCategoryApple,
    SessionCategorySocial,
    SessionCategoryEmail,
    SessionCategoryIdentity,
    SessionCategoryCommerce,
    SessionCategoryBanking,
    SessionCategoryWarnGoogle,
    SessionCategoryWarnMicrosoft,
    SessionCategoryWarnApple,
    SessionCategoryWarnSocial,
    SessionCategoryWarnEmail,
    SessionCategoryWarnIdentity,
    SessionCategoryWarnCommerce,
    SessionCategoryWarnBanking,
    SessionSkippedSensitive,
    SessionSkippedDeviceBound,
    ArtifactsSection,
    ArtifactsScreenshots,
    ArtifactsRecordings,
    ArtifactsPdf,
    ArtifactsEvidence,
    ArtifactsBaselines,
    ArtifactsHar,
    ArtifactsTraces,
    ArtifactsState,
    /// Spec 051: heap snapshot folder (no row in Settings yet).
    ArtifactsHeap,
    ArtifactsStateNote,
    ArtifactsDataHeading,
    ArtifactsViaFlag,
    ArtifactsViaEnv,
    ArtifactsViaConfig,
    ArtifactsViaArtifacts,
    ArtifactsViaDefault,
    ArtifactsOverridden,
    ArtifactsPathHint,
    ArtifactsApply,
    ArtifactsApplyTooltip,
    ArtifactsOpenFolder,
    ArtifactsOpenTooltip,
    ArtifactsMissingFolder,
    ArtifactsReset,
    ArtifactsResetTooltip,
    ArtifactsResetNothing,
    ArtifactsLoading,
    ArtifactsFormatHeading,
    ArtifactsFormatBuiltin,
    ArtifactsFormatNative,
    ArtifactsFormatFfmpeg,
    ArtifactsFfmpegChecking,
    ArtifactsFfmpegMissing,
    ArtifactsErrorRelative,
    ArtifactsErrorParent,
    ArtifactsErrorInvalid,
    ArtifactsErrorRefused,
    ArtifactsErrorUnwritable,
    ArtifactsErrorConfig,
    ArtifactsErrorGeneric,
    ArtifactsErrorOpen,
    UploadsSection,
    UploadsIntro,
    UploadsPerFile,
    UploadsTotal,
    UploadsSizeHint,
    UploadsViaConfig,
    UploadsViaDefault,
    UploadsDefault,
    UploadsApplyTooltip,
    UploadsResetTooltip,
    UploadsResetNothing,
    UploadsOverridden,
    UploadsErrorNumber,
    UploadsErrorRange,
    UploadsErrorBelowFile,
    SettingsNavWindow,
    SettingsNavSessions,
    SettingsNavData,
    SettingsNavAbout,
    SettingsSearch,
    SettingsSearchLabel,
    SettingsNoResults,
    SettingsFoldersHeading,
    SettingsThemeHint,
    SettingsLanguageHint,
    SettingsDistributionHint,
    SettingsSidebarHint,
    SettingsCookieHint,
    // Spec 043-A: review groups and viewport presets.
    GroupCreate,
    GroupCreateTooltip,
    GroupCreateNoRoom,
    GroupCreating,
    GroupError,
    GroupLabel,
    GroupLeader,
    GroupLeaderTooltip,
    GroupMemberTooltip,
    GroupScrollOn,
    GroupScrollOff,
    GroupScrollTooltip,
    GroupNavOn,
    GroupNavOff,
    GroupNavTooltip,
    GroupMode,
    GroupModeSynced,
    GroupModeIndependent,
    GroupModeTooltip,
    GroupDissolve,
    GroupDissolveTooltip,
    PresetMobile,
    PresetTablet,
    PresetDesktop,
    SettingsNavViewports,
    ViewportsIntro,
    ViewportsWidth,
    ViewportsHeight,
    ViewportsDpr,
    ViewportsTouch,
    ViewportsSaved,
    ViewportsDefault,
    ViewportsInvalid,
    ViewportsApplyTooltip,
    ViewportsResetTooltip,
    ViewportsResetNothing,
    SettingsNavAgents,
    SettingsNavProfiles,
    AgentsHint,
    AgentsEmpty,
    AgentsPause,
    AgentsResume,
    AgentsRevoke,
    AgentsRevokeConfirm,
    AgentsPausedNote,
    AgentsEarlierRun,
    AgentsRequests,
    AgentsRequestsOne,
    AgentsRejected,
    AgentsInFlight,
    AgentsAfterPause,
    AgentsAfterRevoke,
    AppliedFull,
    AppliedPartial,
    AppliedNone,
    AppliedSteps,
    AppliedSpace,
    ConnectionActive,
    ConnectionPaused,
    ConnectionRevoked,
    ViaMcp,
    ViaCli,
    ViaGherkin,
    AgeSeconds,
    AgeMinutes,
    AgeHours,
    ActorTooltip,
    ActorNoAuthority,
    ActivityFromAll,
    ActivityFromLabel,
    ProfilesHint,
    ProfilesSteps,
    ProfilesEmpty,
    ProfilesNameLabel,
    ProfilesNameRule,
    ProfilesCreate,
    ProfilesOpen,
    ProfilesDelete,
    ProfilesDeleteConfirm,
    ProfilesInUse,
    ProfilesBusyElsewhere,
    ProfilesNeverUsed,
    ProfilesLastUsed,
    ProfileChip,
    ConfirmCancel,
    MenuManualControl,
    MenuManualControlHint,
    MenuManualControlOff,
    MenuCloseSpace,
    ManualControlBanner,
    ConnectionsId,
    // Spec 044-A: «Informes» settings section (title and search keywords).
    SettingsNavReports,
    ReportsBrandsKeyword,
    ReportsLogoKeyword,
    ReportsLanguageKeyword,
    // Spec 052: «Credenciales» settings section and the sign-in activity kind.
    /// Spec 059.
    SettingsNavUpdates,
    UpdatesKeyword,
    SettingsNavEngines,
    EnginesKeywordBrowsers,
    EnginesKeywordInstall,
    EnginesKeywordDefault,
    SettingsNavCredentials,
    CredentialsKeywordPassword,
    CredentialsKeywordTotp,
    CredentialsKeywordSignIn,
    KindLogin,
    KindHandoff,
    HandoffKeyword,
    SettingsNavAgentGlow,
    GlowIntro,
    GlowEnabled,
    GlowEnabledHint,
    GlowComponentsHeading,
    GlowHalo,
    GlowIntensity,
    GlowBlur,
    GlowSpread,
    GlowDots,
    GlowDotSize,
    GlowDotSpacing,
    GlowDotOpacity,
    GlowDotOpacityOnLight,
    GlowAdaptive,
    GlowAdaptiveHint,
    GlowLightThreshold,
    GlowMotionHeading,
    GlowOrganic,
    GlowOrganicHint,
    GlowFlow,
    GlowBreathing,
    GlowFadeIn,
    GlowFadeOut,
    GlowReducedMotion,
    GlowReducedActive,
    GlowColorsHeading,
    GlowColorPrimary,
    GlowColorSecondary,
    GlowColorAmbient,
    GlowColorDots,
    GlowColorHighlight,
    GlowColorDotsOnLight,
    GlowColorInvalid,
    GlowReset,
    GlowFileHint,
    GlowUnavailable,
}

impl Key {
    pub const ALL: [Key; 688] = [
        Key::Descriptor,
        Key::Workspaces,
        Key::ActiveSpacesOne,
        Key::ActiveSpacesMany,
        Key::SpaceTitle,
        Key::EmptyTitle,
        Key::EmptyBody,
        Key::NoFrame,
        Key::EngineStill,
        Key::EngineNoPicture,
        Key::EngineNoTools,
        Key::EngineMenuNote,
        Key::NoUrl,
        Key::AgentCursor,
        Key::PhaseCreated,
        Key::PhaseLoading,
        Key::PhaseLoaded,
        Key::PhaseFailed,
        Key::PhaseCrashed,
        Key::PhaseClosing,
        Key::PhaseClosed,
        Key::ThemeSystem,
        Key::ThemeLight,
        Key::ThemeDark,
        Key::ThemeTooltip,
        Key::ThemeForced,
        Key::ThemeForcedTooltip,
        Key::LanguageTooltip,
        Key::LanguageSpanish,
        Key::LanguageEnglish,
        Key::LanguageSystemShort,
        Key::LanguageSystemSpanish,
        Key::LanguageSystemEnglish,
        Key::RestoreTooltip,
        Key::BackgroundRunning,
        Key::Recording,
        Key::MemoryNotAvailable,
        Key::MemoryShared,
        Key::MemoryStale,
        Key::MemoryScope,
        Key::MemorySharedWith,
        Key::MemoryMetricPss,
        Key::MemoryMetricRss,
        Key::MemoryMetricMixed,
        Key::MemoryMeasuredAgo,
        Key::MemoryStaleNote,
        Key::MemoryLastMeasured,
        Key::MemoryReasonNotMeasured,
        Key::MemoryReasonUnsupported,
        Key::MemoryReasonNoProcess,
        Key::AppMemory,
        Key::AppMemoryNotAvailable,
        Key::AppMemoryTooltip,
        Key::AppMemoryUnattributed,
        Key::MemoryTypeBrowser,
        Key::MemoryTypeRenderer,
        Key::MemoryTypeGpu,
        Key::MemoryTypeUtility,
        Key::MemoryTypeZygote,
        Key::MemoryTypeOther,
        Key::MonitorMenuTitle,
        Key::MonitorCursor,
        Key::MonitorPrimary,
        Key::MonitorPrimaryChoice,
        Key::MonitorTooltip,
        Key::MonitorOverride,
        Key::MonitorMissing,
        Key::BreadcrumbOverview,
        Key::BreadcrumbFocus,
        Key::ObserveOnly,
        Key::ObserveOnlyTooltip,
        Key::ControlSocket,
        Key::ControlSocketTooltip,
        Key::ControlStdin,
        Key::ControlStdinTooltip,
        Key::ControlNone,
        Key::ControlNoneTooltip,
        Key::Settings,
        Key::SettingsTheme,
        Key::SettingsLanguage,
        Key::SpacesHeading,
        Key::CollapseSidebar,
        Key::ExpandSidebar,
        Key::FilterHint,
        Key::FilterEmpty,
        Key::Resources,
        Key::SidebarSplitter,
        Key::AgentTooltip,
        Key::SelectTooltip,
        Key::Overview,
        Key::OverviewTooltip,
        Key::Focus,
        Key::FocusTooltip,
        Key::FocusNeedsSelection,
        Key::Distribution,
        Key::DistributionAuto,
        Key::DistributionGrid,
        Key::DistributionMixed,
        Key::DistributionTooltip,
        Key::FitView,
        Key::FitTooltip,
        Key::ActualSize,
        Key::ActualSizeTooltip,
        Key::ViewScale,
        Key::PageNoPage,
        Key::ViewportMobile,
        Key::EmulationMobile,
        Key::ViewportMobileTooltip,
        Key::EmulationMobileTooltip,
        Key::FocusSpace,
        Key::SpaceMenu,
        Key::CopyUrl,
        Key::CopyId,
        Key::CopyUrlTooltip,
        Key::BrowserViewport,
        Key::BrowserViewportNote,
        Key::SpaceIdLabel,
        Key::MemoryHeading,
        Key::ColumnSplitter,
        Key::RowSplitter,
        Key::SideSplitter,
        Key::AgentsOne,
        Key::AgentsMany,
        Key::AgentsTooltip,
        Key::MemoryUpdated,
        Key::SpacesOne,
        Key::SpacesMany,
        Key::SecuritySecure,
        Key::SecurityCertificate,
        Key::SecurityMixed,
        Key::SecurityNotSecureHttps,
        Key::SecurityInsecure,
        Key::SecurityInsecureTooltip,
        Key::SecurityLocal,
        Key::SecurityNeutral,
        Key::Inspector,
        Key::InspectorTooltip,
        Key::InspectorClose,
        Key::InspectorCollapse,
        Key::InspectorExpand,
        Key::InspectorSplitter,
        Key::InspectorNoSelection,
        Key::InspectorInspecting,
        Key::TabConsole,
        Key::TabNetwork,
        Key::TabActivity,
        Key::TabDetails,
        Key::TabTooltip,
        Key::OpenConsole,
        Key::ConsoleFilterHint,
        Key::LevelAll,
        Key::LevelErrors,
        Key::LevelWarnings,
        Key::LevelError,
        Key::LevelWarning,
        Key::LevelInfo,
        Key::LevelLog,
        Key::LevelDebug,
        Key::LevelChipTooltip,
        Key::ConsoleClearView,
        Key::ConsoleClearTooltip,
        Key::ConsoleRestoreView,
        Key::CopyVisible,
        Key::CopyVisibleTooltip,
        Key::CopyEntry,
        Key::ConsoleEmpty,
        Key::FilterNoMatch,
        Key::ConsoleCapture,
        Key::DroppedOld,
        Key::HiddenByClear,
        Key::JumpLatest,
        Key::Truncated,
        Key::NetworkFilterHint,
        Key::NetworkFailedOnly,
        Key::NetworkFailedTooltip,
        Key::NetworkSource,
        Key::NetworkPending,
        Key::NetworkEmpty,
        Key::NetworkFailedLabel,
        Key::ColMethod,
        Key::ColStatus,
        Key::ColType,
        Key::ColUrl,
        Key::ColSize,
        Key::ColTime,
        Key::ColWhen,
        Key::ColLevel,
        Key::ColMessage,
        Key::ColOrigin,
        Key::ColKind,
        Key::ColEvent,
        Key::ActivityFilterHint,
        Key::ActivitySource,
        Key::ActivityEmpty,
        Key::KindCommand,
        Key::KindNavigation,
        Key::KindDialog,
        Key::KindPopup,
        Key::KindDownload,
        Key::KindFileChooser,
        Key::KindConsent,
        Key::ChannelSocket,
        Key::ChannelStdin,
        Key::ChannelWindow,
        Key::ChannelGroup,
        Key::NavStart,
        Key::NavCommit,
        Key::NavFinish,
        Key::NavFail,
        Key::OutcomeOk,
        Key::OutcomeError,
        Key::DetailId,
        Key::DetailUrl,
        Key::DetailTitle,
        Key::DetailState,
        Key::DetailSecurity,
        Key::DetailSecurityUnknown,
        Key::DetailViewport,
        Key::DetailScale,
        Key::DetailScaleNote,
        Key::DetailScaleUnknown,
        Key::DetailMemory,
        Key::DetailLease,
        Key::DetailLeaseNone,
        Key::DetailLeaseExpires,
        Key::DetailEmulation,
        Key::DetailEmulationNone,
        Key::DetailPolicies,
        Key::DetailRecording,
        Key::DetailRecordingOff,
        Key::DetailProfile,
        Key::ProfileTemporary,
        Key::ProfilePersistent,
        Key::DetailOpener,
        Key::DetailNavigation,
        Key::DetailDialog,
        Key::CopyValue,
        Key::ShortcutsHeading,
        Key::PanelTooltip,
        Key::TabSeo,
        Key::TabPerformance,
        Key::FilesCount,
        Key::ActivityTruncated,
        Key::Refresh,
        Key::RefreshTooltip,
        Key::SeoSourceBadge,
        Key::LabBadge,
        Key::ReadAgo,
        Key::InsightsWaiting,
        Key::LabHeading,
        Key::LabNote,
        Key::InsightsHeading,
        Key::InsightsNote,
        Key::InsightsNone,
        Key::InsightsMore,
        Key::AttributionHeading,
        Key::InsightSaves,
        Key::ShiftsCount,
        Key::ShiftsOne,
        Key::PhaseLoadDelay,
        Key::PhaseLoadTime,
        Key::PhaseRenderDelay,
        Key::PhaseInputDelay,
        Key::PhaseProcessing,
        Key::PhasePresentation,
        Key::RuleLcpBreakdown,
        Key::RuleRenderBlocking,
        Key::RuleDocumentLatency,
        Key::RuleImageDelivery,
        Key::RuleClsCulprits,
        Key::RuleLongTasks,
        Key::RuleThirdParties,
        Key::RuleCacheHeaders,
        Key::HintLcpTtfb,
        Key::HintLcpLoadDelay,
        Key::HintLcpLoadTime,
        Key::HintLcpRenderDelay,
        Key::HintRenderBlocking,
        Key::HintDocumentLatency,
        Key::HintImageDelivery,
        Key::HintClsCulprits,
        Key::HintLongTask,
        Key::HintThirdParties,
        Key::HintCacheHeaders,
        Key::FieldHeading,
        Key::FieldNoKey,
        Key::FieldInternal,
        Key::FieldAsk,
        Key::FieldAskTooltip,
        Key::FieldPending,
        Key::FieldNote,
        Key::NotAvailable,
        Key::SeoSummary,
        Key::CharsCount,
        Key::SeoTitle,
        Key::SeoMissingTitle,
        Key::SeoDescription,
        Key::SeoMissingDescription,
        Key::SeoCanonical,
        Key::SeoMissingCanonical,
        Key::SeoIndexable,
        Key::SeoNotIndexable,
        Key::SeoIndexing,
        Key::SeoNoHeader,
        Key::SeoLanguage,
        Key::SeoMissingLang,
        Key::SeoAlternates,
        Key::SeoNoXDefault,
        Key::SeoNone,
        Key::SeoSocial,
        Key::SeoNoSocial,
        Key::SeoJsonLd,
        Key::SeoInvalid,
        Key::SeoNoType,
        Key::SeoHeadings,
        Key::SeoEmptyHeading,
        Key::SeoOutlineTruncated,
        Key::SeoImages,
        Key::SeoImagesValue,
        Key::SeoIssues,
        Key::SeoHeuristicNote,
        Key::SeoNoIssues,
        Key::RatingGood,
        Key::RatingNeedsImprovement,
        Key::RatingPoor,
        Key::VitalLcp,
        Key::VitalCls,
        Key::VitalInp,
        Key::VitalFcp,
        Key::VitalTtfb,
        Key::ReasonNoInteraction,
        Key::ReasonNotReported,
        Key::ReasonNoFieldData,
        Key::CoreVital,
        Key::Diagnostic,
        Key::ThresholdsTooltip,
        Key::PerfNavigation,
        Key::PerfNavigationType,
        Key::PerfHeap,
        Key::PerfHeapUsed,
        Key::PerfHeapNote,
        Key::PerfResources,
        Key::PerfResourcesTotal,
        Key::PerfRequests,
        Key::PerfErrors,
        Key::PerfResourcesNote,
        Key::PrefsTitle,
        Key::PrefsClose,
        Key::PrefsAppearance,
        Key::PrefsThemeTooltip,
        Key::PrefsWindow,
        Key::PrefsView,
        Key::PrefsSidebarCollapsed,
        Key::PrefsCursorHint,
        Key::PrefsPrimaryBadge,
        Key::PrefsNextLaunch,
        Key::PrefsMoveNow,
        Key::PrefsMoveNowTooltip,
        Key::ShortcutInspector,
        Key::ShortcutTabs,
        Key::ShortcutSidebar,
        Key::ShortcutFocus,
        Key::ShortcutEscape,
        Key::ShortcutSpaces,
        Key::ShortcutTab,
        Key::ShortcutArrows,
        Key::ShortcutPages,
        Key::CanopyGrid,
        Key::CanopyPageRulers,
        Key::CanopyXray,
        Key::CanopyBreakpoints,
        Key::CanopyRulers,
        Key::CanopyDrawings,
        Key::CanopyMarks,
        Key::CanopyReference,
        Key::CanopyIndicator,
        Key::CanopyIndicatorTooltip,
        Key::CanopyMenuHeading,
        Key::CanopyContentHeading,
        Key::CanopyContentEmpty,
        Key::CanopyClear,
        Key::CanopyClearTooltip,
        Key::CanopyErrorLease,
        Key::CanopyErrorUnavailable,
        Key::CanopyErrorGeneric,
        Key::AboutTitle,
        Key::AboutOpen,
        Key::AboutClose,
        Key::AboutVersion,
        Key::AboutIncludes,
        Key::AboutAuthor,
        Key::CanopyTagline,
        Key::MitLicense,
        Key::InstallInChrome,
        Key::InstallInChromeTooltip,
        Key::OpenLinkFailed,
        Key::SessionMenuHeading,
        Key::SessionMenuNote,
        Key::SessionSource,
        Key::SessionDefaultOption,
        Key::SessionDefaultMark,
        Key::SessionLastUsedMark,
        Key::SessionLoadingSources,
        Key::SessionNoSources,
        Key::SessionDomains,
        Key::SessionDomainsHint,
        Key::SessionAllDomains,
        Key::SessionAllDomainsWarning,
        Key::SessionSignoutWarning,
        Key::SessionConfirm,
        Key::SessionIncludeSession,
        Key::SessionConnect,
        Key::SessionConnecting,
        Key::SessionBlockedNoSource,
        Key::SessionBlockedNoDomains,
        Key::SessionBlockedInvalid,
        Key::SessionBlockedTooMany,
        Key::SessionBlockedConfirm,
        Key::SessionConnected,
        Key::SessionNone,
        Key::SessionDisconnect,
        Key::SessionDisconnectTooltip,
        Key::SessionImportUnverified,
        Key::SessionImportUnsupported,
        Key::SessionImportPreview,
        Key::SessionOpenQaProfiles,
        Key::SessionAllDomainsShort,
        Key::SessionCookiesOne,
        Key::SessionCookiesMany,
        Key::SessionChipMany,
        Key::SessionChipTooltip,
        Key::SimulatedNetwork,
        Key::SimulatedNetworkTooltip,
        Key::SessionCustomDir,
        Key::SessionImported,
        Key::SessionErrorKeyring,
        Key::SessionErrorSourceNotFound,
        Key::SessionErrorProfileNotFound,
        Key::SessionErrorLimit,
        Key::SessionErrorNoSource,
        Key::SessionErrorDb,
        Key::SessionErrorUnsupported,
        Key::SessionErrorLease,
        Key::SessionErrorGeneric,
        Key::PrefsCookieDefault,
        Key::PrefsCookieAuto,
        Key::PrefsCookieAutoHint,
        Key::PrefsCookieEffective,
        Key::PrefsCookieOverride,
        Key::PrefsCookieNone,
        Key::SessionViaAuto,
        Key::SessionViaStateFile,
        Key::SessionViaConfig,
        Key::SessionViaExplicit,
        Key::SessionSensitiveHeading,
        Key::SessionCategoryGoogle,
        Key::SessionCategoryMicrosoft,
        Key::SessionCategoryApple,
        Key::SessionCategorySocial,
        Key::SessionCategoryEmail,
        Key::SessionCategoryIdentity,
        Key::SessionCategoryCommerce,
        Key::SessionCategoryBanking,
        Key::SessionCategoryWarnGoogle,
        Key::SessionCategoryWarnMicrosoft,
        Key::SessionCategoryWarnApple,
        Key::SessionCategoryWarnSocial,
        Key::SessionCategoryWarnEmail,
        Key::SessionCategoryWarnIdentity,
        Key::SessionCategoryWarnCommerce,
        Key::SessionCategoryWarnBanking,
        Key::SessionSkippedSensitive,
        Key::SessionSkippedDeviceBound,
        Key::ArtifactsSection,
        Key::ArtifactsScreenshots,
        Key::ArtifactsRecordings,
        Key::ArtifactsPdf,
        Key::ArtifactsEvidence,
        Key::ArtifactsBaselines,
        Key::ArtifactsHar,
        Key::ArtifactsTraces,
        Key::ArtifactsState,
        Key::ArtifactsHeap,
        Key::ArtifactsStateNote,
        Key::ArtifactsDataHeading,
        Key::ArtifactsViaFlag,
        Key::ArtifactsViaEnv,
        Key::ArtifactsViaConfig,
        Key::ArtifactsViaArtifacts,
        Key::ArtifactsViaDefault,
        Key::ArtifactsOverridden,
        Key::ArtifactsPathHint,
        Key::ArtifactsApply,
        Key::ArtifactsApplyTooltip,
        Key::ArtifactsOpenFolder,
        Key::ArtifactsOpenTooltip,
        Key::ArtifactsMissingFolder,
        Key::ArtifactsReset,
        Key::ArtifactsResetTooltip,
        Key::ArtifactsResetNothing,
        Key::ArtifactsLoading,
        Key::ArtifactsFormatHeading,
        Key::ArtifactsFormatBuiltin,
        Key::ArtifactsFormatNative,
        Key::ArtifactsFormatFfmpeg,
        Key::ArtifactsFfmpegChecking,
        Key::ArtifactsFfmpegMissing,
        Key::ArtifactsErrorRelative,
        Key::ArtifactsErrorParent,
        Key::ArtifactsErrorInvalid,
        Key::ArtifactsErrorRefused,
        Key::ArtifactsErrorUnwritable,
        Key::ArtifactsErrorConfig,
        Key::ArtifactsErrorGeneric,
        Key::ArtifactsErrorOpen,
        Key::UploadsSection,
        Key::UploadsIntro,
        Key::UploadsPerFile,
        Key::UploadsTotal,
        Key::UploadsSizeHint,
        Key::UploadsViaConfig,
        Key::UploadsViaDefault,
        Key::UploadsDefault,
        Key::UploadsApplyTooltip,
        Key::UploadsResetTooltip,
        Key::UploadsResetNothing,
        Key::UploadsOverridden,
        Key::UploadsErrorNumber,
        Key::UploadsErrorRange,
        Key::UploadsErrorBelowFile,
        Key::SettingsNavWindow,
        Key::SettingsNavSessions,
        Key::SettingsNavData,
        Key::SettingsNavAbout,
        Key::SettingsSearch,
        Key::SettingsSearchLabel,
        Key::SettingsNoResults,
        Key::SettingsFoldersHeading,
        Key::SettingsThemeHint,
        Key::SettingsLanguageHint,
        Key::SettingsDistributionHint,
        Key::SettingsSidebarHint,
        Key::SettingsCookieHint,
        Key::GroupCreate,
        Key::GroupCreateTooltip,
        Key::GroupCreateNoRoom,
        Key::GroupCreating,
        Key::GroupError,
        Key::GroupLabel,
        Key::GroupLeader,
        Key::GroupLeaderTooltip,
        Key::GroupMemberTooltip,
        Key::GroupScrollOn,
        Key::GroupScrollOff,
        Key::GroupScrollTooltip,
        Key::GroupNavOn,
        Key::GroupNavOff,
        Key::GroupNavTooltip,
        Key::GroupMode,
        Key::GroupModeSynced,
        Key::GroupModeIndependent,
        Key::GroupModeTooltip,
        Key::GroupDissolve,
        Key::GroupDissolveTooltip,
        Key::PresetMobile,
        Key::PresetTablet,
        Key::PresetDesktop,
        Key::SettingsNavViewports,
        Key::ViewportsIntro,
        Key::ViewportsWidth,
        Key::ViewportsHeight,
        Key::ViewportsDpr,
        Key::ViewportsTouch,
        Key::ViewportsSaved,
        Key::ViewportsDefault,
        Key::ViewportsInvalid,
        Key::ViewportsApplyTooltip,
        Key::ViewportsResetTooltip,
        Key::ViewportsResetNothing,
        Key::SettingsNavAgents,
        Key::SettingsNavProfiles,
        Key::AgentsHint,
        Key::AgentsEmpty,
        Key::AgentsPause,
        Key::AgentsResume,
        Key::AgentsRevoke,
        Key::AgentsRevokeConfirm,
        Key::AgentsPausedNote,
        Key::AgentsEarlierRun,
        Key::AgentsRequests,
        Key::AgentsRequestsOne,
        Key::AgentsRejected,
        Key::AgentsInFlight,
        Key::AgentsAfterPause,
        Key::AgentsAfterRevoke,
        Key::AppliedFull,
        Key::AppliedPartial,
        Key::AppliedNone,
        Key::AppliedSteps,
        Key::AppliedSpace,
        Key::ConnectionActive,
        Key::ConnectionPaused,
        Key::ConnectionRevoked,
        Key::ViaMcp,
        Key::ViaCli,
        Key::ViaGherkin,
        Key::AgeSeconds,
        Key::AgeMinutes,
        Key::AgeHours,
        Key::ActorTooltip,
        Key::ActorNoAuthority,
        Key::ActivityFromAll,
        Key::ActivityFromLabel,
        Key::ProfilesHint,
        Key::ProfilesSteps,
        Key::ProfilesEmpty,
        Key::ProfilesNameLabel,
        Key::ProfilesNameRule,
        Key::ProfilesCreate,
        Key::ProfilesOpen,
        Key::ProfilesDelete,
        Key::ProfilesDeleteConfirm,
        Key::ProfilesInUse,
        Key::ProfilesBusyElsewhere,
        Key::ProfilesNeverUsed,
        Key::ProfilesLastUsed,
        Key::ProfileChip,
        Key::ConfirmCancel,
        Key::MenuManualControl,
        Key::MenuManualControlHint,
        Key::MenuManualControlOff,
        Key::MenuCloseSpace,
        Key::ManualControlBanner,
        Key::ConnectionsId,
        Key::SettingsNavReports,
        Key::ReportsBrandsKeyword,
        Key::ReportsLogoKeyword,
        Key::ReportsLanguageKeyword,
        Key::SettingsNavUpdates,
        Key::UpdatesKeyword,
        Key::SettingsNavEngines,
        Key::EnginesKeywordBrowsers,
        Key::EnginesKeywordInstall,
        Key::EnginesKeywordDefault,
        Key::SettingsNavCredentials,
        Key::CredentialsKeywordPassword,
        Key::CredentialsKeywordTotp,
        Key::CredentialsKeywordSignIn,
        Key::KindLogin,
        Key::KindHandoff,
        Key::HandoffKeyword,
        Key::SettingsNavAgentGlow,
        Key::GlowIntro,
        Key::GlowEnabled,
        Key::GlowEnabledHint,
        Key::GlowComponentsHeading,
        Key::GlowHalo,
        Key::GlowIntensity,
        Key::GlowBlur,
        Key::GlowSpread,
        Key::GlowDots,
        Key::GlowDotSize,
        Key::GlowDotSpacing,
        Key::GlowDotOpacity,
        Key::GlowDotOpacityOnLight,
        Key::GlowAdaptive,
        Key::GlowAdaptiveHint,
        Key::GlowLightThreshold,
        Key::GlowMotionHeading,
        Key::GlowOrganic,
        Key::GlowOrganicHint,
        Key::GlowFlow,
        Key::GlowBreathing,
        Key::GlowFadeIn,
        Key::GlowFadeOut,
        Key::GlowReducedMotion,
        Key::GlowReducedActive,
        Key::GlowColorsHeading,
        Key::GlowColorPrimary,
        Key::GlowColorSecondary,
        Key::GlowColorAmbient,
        Key::GlowColorDots,
        Key::GlowColorHighlight,
        Key::GlowColorDotsOnLight,
        Key::GlowColorInvalid,
        Key::GlowReset,
        Key::GlowFileHint,
        Key::GlowUnavailable,
    ];
}

pub fn tr(locale: Locale, key: Key) -> &'static str {
    match locale {
        Locale::Es => es(key),
        Locale::En => en(key),
    }
}

/// Translation with `{n}` substituted (`{next}` is replaced by the caller).
pub fn tr_n(locale: Locale, key: Key, n: impl std::fmt::Display) -> String {
    tr(locale, key).replace("{n}", &n.to_string())
}

/// Plural-aware "N spaces" of the status bar.
pub fn spaces(locale: Locale, count: usize) -> String {
    tr_n(
        locale,
        if count == 1 {
            Key::SpacesOne
        } else {
            Key::SpacesMany
        },
        count,
    )
}

/// Plural-aware "N agents with a lease".
pub fn agents(locale: Locale, count: usize) -> String {
    tr_n(
        locale,
        if count == 1 {
            Key::AgentsOne
        } else {
            Key::AgentsMany
        },
        count,
    )
}

/// Plural-aware "N active spaces".
pub fn active_spaces(locale: Locale, count: usize) -> String {
    let key = if count == 1 {
        Key::ActiveSpacesOne
    } else {
        Key::ActiveSpacesMany
    };
    tr_n(locale, key, count)
}

fn es(key: Key) -> &'static str {
    match key {
        Key::SettingsNavUpdates => "Actualizaciones",
        Key::UpdatesKeyword => "Buscar versión nueva",
        Key::SettingsNavEngines => "Motores web",
        Key::EnginesKeywordBrowsers => "Chromium Firefox WebKit Servo",
        Key::EnginesKeywordInstall => "Instalar motor",
        Key::EnginesKeywordDefault => "Motor por defecto",
        Key::SettingsNavCredentials => "Credenciales",
        Key::CredentialsKeywordPassword => "Contraseña",
        Key::CredentialsKeywordTotp => "TOTP segundo factor",
        Key::CredentialsKeywordSignIn => "Iniciar sesión",
        Key::KindLogin => "Inicio de sesión",
        Key::KindHandoff => "Cesión",
        Key::HandoffKeyword => "Cesión de control notificación",
        Key::ConnectionsId => "Sesión {n}",
        Key::SettingsNavAgents => "Agentes",
        Key::SettingsNavProfiles => "Perfiles de QA",
        Key::AgentsHint => {
            "Clientes que han enviado órdenes a esta ventana. Cada cliente declara su propio nombre: sirve para reconocerlo, no da permisos. El bloqueo de un espacio (lease) sigue siendo la única autoridad."
        }
        Key::AgentsEmpty => "Aún no se ha conectado ningún cliente.",
        Key::AgentsPause => "Pausar",
        Key::AgentsResume => "Reanudar",
        Key::AgentsRevoke => "Revocar",
        Key::AgentsRevokeConfirm => {
            "¿Revocar «{n}»? Todas sus órdenes se rechazarán hasta que el cliente se vuelva a conectar o, si reinicias Nautaz, hasta que lo reanudes."
        }
        Key::AgentsPausedNote => "En pausa: puede leer, pero sus cambios se rechazan sin efecto.",
        Key::AgentsEarlierRun => {
            "Se detuvo antes de reiniciar Nautaz: afecta a todas las sesiones de este agente hasta que lo reanudes."
        }
        Key::AgentsRequests => "{n} órdenes",
        Key::AgentsRequestsOne => "{n} orden",
        Key::AgentsRejected => "rechazadas: {n}",
        Key::AgentsInFlight => "{n} en curso: pausar no la interrumpe, termina sola",
        Key::AgentsAfterPause => "{n} en curso al pausar",
        Key::AgentsAfterRevoke => "{n} en curso al revocar",
        Key::AppliedFull => "aplicado entero",
        Key::AppliedPartial => "aplicado en parte",
        Key::AppliedNone => "no se aplicó",
        Key::AppliedSteps => "pasos: {n} de {m}",
        Key::AppliedSpace => "espacio {n}",
        Key::ConnectionActive => "Activa",
        Key::ConnectionPaused => "En pausa",
        Key::ConnectionRevoked => "Revocada",
        Key::ViaMcp => "MCP",
        Key::ViaCli => "CLI",
        Key::ViaGherkin => "Gherkin",
        Key::AgeSeconds => "hace {n} s",
        Key::AgeMinutes => "hace {n} min",
        Key::AgeHours => "hace {n} h",
        Key::ActorTooltip => "Último cambio: {n}",
        Key::ActorNoAuthority => "El nombre lo declara el cliente y no da permisos.",
        Key::ActivityFromAll => "Todas las procedencias",
        Key::ActivityFromLabel => "Procedencia",
        Key::ProfilesHint => {
            "Perfiles con su propio inicio de sesión, guardados entre sesiones. Un perfil se abre en un solo espacio a la vez."
        }
        Key::ProfilesSteps => {
            "Para iniciar sesión: abre un espacio con el perfil, activa «Control manual» en su menú «…», entra en el sitio y cierra el espacio para guardarlo."
        }
        Key::ProfilesEmpty => "Aún no hay perfiles de QA.",
        Key::ProfilesNameLabel => "Nombre del perfil",
        Key::ProfilesNameRule => "Minúsculas, números, - y _ (hasta 40).",
        Key::ProfilesCreate => "Crear perfil",
        Key::ProfilesOpen => "Abrir espacio",
        Key::ProfilesDelete => "Eliminar",
        Key::ProfilesDeleteConfirm => {
            "¿Eliminar «{n}» y su inicio de sesión? No se puede deshacer."
        }
        Key::ProfilesInUse => "Abierto en un espacio",
        Key::ProfilesBusyElsewhere => "En uso por otro proceso de Nautaz",
        Key::ProfilesNeverUsed => "Sin usar",
        Key::ProfilesLastUsed => "Último uso: {n}",
        Key::ProfileChip => "Perfil de QA: {n}",
        Key::ConfirmCancel => "Cancelar",
        Key::MenuManualControl => "Control manual",
        Key::MenuManualControlHint => "Tus clics y teclas van a esta página. Esc para salir.",
        Key::MenuManualControlOff => "Salir del control manual",
        Key::MenuCloseSpace => "Cerrar espacio",
        Key::ManualControlBanner => "Control manual · Esc para salir",
        Key::Descriptor => "El navegador que tus agentes pueden controlar",
        Key::Workspaces => "Espacios de trabajo",
        Key::ActiveSpacesOne => "{n} espacio activo",
        Key::ActiveSpacesMany => "{n} espacios activos",
        Key::SpaceTitle => "Espacio {n}",
        Key::EmptyTitle => "El siguiente movimiento es de tu agente.",
        Key::EmptyBody => "Crea un espacio mediante el protocolo JSONL para observar su página.",
        Key::NoFrame => "Sin frame todavía",
        Key::EngineStill => "{n} · última captura, no en directo",
        Key::EngineNoPicture => {
            "{n} no muestra aquí la página en directo. Se verá la última captura que pida un agente."
        }
        Key::EngineNoTools => "Esta información no está disponible en los espacios de {n}.",
        Key::EngineMenuNote => "En {n} no hay control manual, sesiones, credenciales ni Canopy.",
        Key::NoUrl => "Sin URL",
        Key::AgentCursor => "Agente",
        Key::PhaseCreated => "Creado",
        Key::PhaseLoading => "Cargando",
        Key::PhaseLoaded => "Carga completa",
        Key::PhaseFailed => "Error",
        Key::PhaseCrashed => "Renderer caído",
        Key::PhaseClosing => "Cerrando",
        Key::PhaseClosed => "Cerrado",
        Key::ThemeSystem => "Sistema",
        Key::ThemeLight => "Claro",
        Key::ThemeDark => "Oscuro",
        Key::ThemeTooltip => "Tema: {n}. Clic para cambiar a {next}.",
        Key::ThemeForced => "Forzado",
        Key::ThemeForcedTooltip => {
            "Tema: {n}. Forzado por NAUTAZ_THEME; el control está bloqueado."
        }
        Key::LanguageTooltip => "Idioma de la interfaz",
        Key::LanguageSpanish => "Español",
        Key::LanguageEnglish => "Inglés",
        Key::LanguageSystemShort => "Auto",
        Key::LanguageSystemSpanish => "Sistema (español)",
        Key::LanguageSystemEnglish => "Sistema (inglés)",
        Key::RestoreTooltip => "Volver al mosaico (Esc o doble clic en la cabecera)",
        Key::BackgroundRunning => "{n} en segundo plano, sin pausa",
        Key::Recording => "Grabando",
        Key::MemoryNotAvailable => "RAM no disponible",
        Key::MemoryShared => "RAM proceso {n}",
        Key::MemoryStale => "{n} · desactualizada",
        Key::MemoryScope => {
            "Alcance: procesos de este espacio (página principal e iframes de otro origen). No es el heap de JavaScript."
        }
        Key::MemorySharedWith => {
            "Proceso compartido con {n} espacio(s) más: la cifra es la RAM de todo el proceso y el total no la suma dos veces."
        }
        Key::MemoryMetricPss => {
            "Métrica: PSS (las páginas compartidas se reparten entre procesos)."
        }
        Key::MemoryMetricRss => "Métrica: RSS (las páginas compartidas cuentan en cada proceso).",
        Key::MemoryMetricMixed => "Métrica: PSS y RSS mezcladas.",
        Key::MemoryMeasuredAgo => "Medida hace {n} s.",
        Key::MemoryStaleNote => "Dato desactualizado: el muestreo no se ha renovado.",
        Key::MemoryLastMeasured => "Última medición hace {n} s:",
        Key::MemoryReasonNotMeasured => "Aún sin medir.",
        Key::MemoryReasonUnsupported => "Esta plataforma no mide la memoria.",
        Key::MemoryReasonNoProcess => {
            "Ningún proceso medido aloja este espacio (renderer terminado o aún sin crear)."
        }
        Key::AppMemory => "RAM total {n}",
        Key::AppMemoryNotAvailable => "RAM total no disponible",
        Key::AppMemoryTooltip => {
            "Todos los procesos de Nautaz medidos una vez cada uno: navegador, GPU, red/utilidades y renderers (procesos: {n})."
        }
        Key::AppMemoryUnattributed => "Renderers sin espacio (reserva de Chromium): {n}.",
        Key::MemoryTypeBrowser => "navegador",
        Key::MemoryTypeRenderer => "renderer",
        Key::MemoryTypeGpu => "GPU",
        Key::MemoryTypeUtility => "utilidad",
        Key::MemoryTypeZygote => "zygote",
        Key::MemoryTypeOther => "otro",
        Key::MonitorMenuTitle => "Abrir en monitor",
        Key::MonitorCursor => "Donde está el cursor",
        Key::MonitorPrimary => "principal",
        Key::MonitorPrimaryChoice => "Monitor principal",
        Key::MonitorTooltip => {
            "Abrir en monitor: {n}. Se guarda para el próximo arranque; elegir un monitor también mueve la ventana ahora."
        }
        Key::MonitorOverride => {
            "Este arranque lo fija {n}; tu elección se aplica cuando no se use."
        }
        Key::MonitorMissing => "{n} (no conectado)",
        Key::BreadcrumbOverview => "Vista general",
        Key::BreadcrumbFocus => "Enfoque",
        Key::ObserveOnly => "Solo observación",
        Key::ObserveOnlyTooltip => {
            "Clics, teclado y rueda sobre las vistas no llegan a las páginas: el agente conserva el control."
        }
        Key::ControlSocket => "Socket activo",
        Key::ControlSocketTooltip => {
            "Este proceso atiende `nautaz cli` y MCP por su socket. Cada petición abre su propia conexión, así que no hay recuento de clientes."
        }
        Key::ControlStdin => "Control por stdin",
        Key::ControlStdinTooltip => "El proceso recibe comandos JSONL por stdin; no hay socket.",
        Key::ControlNone => "Sin canal de control",
        Key::ControlNoneTooltip => {
            "stdin está cerrado y no hay socket: la ventana solo observa los espacios existentes."
        }
        Key::Settings => "Ajustes",
        Key::SettingsTheme => "Tema",
        Key::SettingsLanguage => "Idioma",
        Key::SpacesHeading => "Espacios",
        Key::CollapseSidebar => "Plegar la lista de espacios (Ctrl+B)",
        Key::ExpandSidebar => "Desplegar la lista de espacios (Ctrl+B)",
        Key::FilterHint => "Filtrar espacios…",
        Key::FilterEmpty => "Ningún espacio coincide",
        Key::Resources => "Recursos",
        Key::SidebarSplitter => "Ancho de la lista de espacios (flechas para ajustar)",
        Key::AgentTooltip => "Agente: {n} (propietario del lease del espacio)",
        Key::SelectTooltip => "Seleccionar; doble clic para enfocar. No toca la sesión.",
        Key::Overview => "Vista general",
        Key::OverviewTooltip => "Volver a ver todos los espacios (Esc). Las sesiones no cambian.",
        Key::Focus => "Enfocar",
        Key::FocusTooltip => {
            "Ampliar el espacio seleccionado (Ctrl+Shift+F); los demás siguen funcionando."
        }
        Key::FocusNeedsSelection => "Selecciona un espacio para enfocarlo.",
        Key::Distribution => "Distribución",
        Key::DistributionAuto => "Automática",
        Key::DistributionGrid => "Mosaico",
        Key::DistributionMixed => "Mixta",
        Key::DistributionTooltip => {
            "Automática usa la mixta cuando hay viewports verticales y horizontales. Mixta reserva una columna para los verticales."
        }
        Key::FitView => "Ajustar",
        Key::FitTooltip => {
            "Escala local para que cada página quepa en su panel. No cambia el viewport del navegador."
        }
        Key::ActualSize => "100 %",
        Key::ActualSizeTooltip => {
            "Tamaño real con desplazamiento local; la rueda desplaza la vista, no la página."
        }
        Key::ViewScale => "Vista {n} %",
        Key::PageNoPage => "Sin página",
        Key::ViewportMobile => "Viewport móvil",
        Key::EmulationMobile => "Emulación móvil",
        Key::ViewportMobileTooltip => {
            "Solo cambian las dimensiones del viewport; no hay emulación de agente de usuario y touch."
        }
        Key::EmulationMobileTooltip => {
            "El agente aplicó emulación real: agente de usuario y touch."
        }
        Key::FocusSpace => {
            "Enfocar {n} (o doble clic en la cabecera). Los demás siguen funcionando."
        }
        Key::SpaceMenu => "Más acciones de {n}",
        Key::CopyUrl => "Copiar URL",
        Key::CopyId => "Copiar ID",
        Key::CopyUrlTooltip => "Clic para copiar la URL completa.",
        Key::BrowserViewport => "Viewport del navegador",
        Key::BrowserViewportNote => {
            "Lo usa el agente y afecta al layout de la página. Solo cambia con los comandos `viewport` o `layout fitViewport` (con lease). «Vista» es solo la escala local."
        }
        Key::SpaceIdLabel => "ID {n}",
        Key::MemoryHeading => "Memoria",
        Key::ColumnSplitter => "Divisor entre columnas (flechas para ajustar)",
        Key::RowSplitter => "Divisor entre filas (flechas para ajustar)",
        Key::SideSplitter => "Divisor de la columna vertical (flechas para ajustar)",
        Key::AgentsOne => "{n} agente con lease",
        Key::AgentsMany => "{n} agentes con lease",
        Key::AgentsTooltip => {
            "Propietarios únicos de leases activos. Las conexiones sin lease no se identifican y no se cuentan."
        }
        Key::MemoryUpdated => "Memoria medida hace {n} s",
        Key::SpacesOne => "{n} espacio",
        Key::SpacesMany => "{n} espacios",
        Key::SecuritySecure => "Conexión segura: HTTPS con certificado válido según Chromium.",
        Key::SecurityCertificate => {
            "Problema de certificado: Chromium no valida el certificado de este sitio."
        }
        Key::SecurityMixed => "HTTPS con contenido no seguro cargado en la página.",
        Key::SecurityNotSecureHttps => "HTTPS, pero Chromium no considera segura la conexión.",
        Key::SecurityInsecure => "No seguro",
        Key::SecurityInsecureTooltip => {
            "HTTP sin cifrar: lo que envía la página puede leerse en la red."
        }
        Key::SecurityLocal => "Conexión local a este equipo (HTTP sin salir a la red).",
        Key::SecurityNeutral => "Página sin conexión de red (about:, data:, file:…).",
        Key::Inspector => "Inspector",
        Key::InspectorTooltip => {
            "Mostrar u ocultar el inspector del espacio seleccionado (Ctrl+J)."
        }
        Key::InspectorClose => "Cerrar el inspector (Ctrl+J). Los registros siguen capturándose.",
        Key::InspectorCollapse => "Plegar el inspector",
        Key::InspectorExpand => "Desplegar el inspector",
        Key::InspectorSplitter => "Altura del inspector (flechas arriba/abajo)",
        Key::InspectorNoSelection => {
            "Selecciona un espacio en la lista o en el mosaico para inspeccionarlo."
        }
        Key::InspectorInspecting => "Inspeccionando {n}",
        Key::TabConsole => "Consola",
        Key::TabNetwork => "Red",
        Key::TabActivity => "Actividad",
        Key::TabDetails => "Detalles",
        Key::TabTooltip => "Pestaña {n} del inspector (Ctrl+1–6)",
        Key::OpenConsole => "Abrir la consola de {n}",
        Key::ConsoleFilterHint => "Filtrar mensajes",
        Key::LevelAll => "Todos",
        Key::LevelErrors => "Errores",
        Key::LevelWarnings => "Avisos",
        Key::LevelError => "Error",
        Key::LevelWarning => "Aviso",
        Key::LevelInfo => "Info",
        Key::LevelLog => "Log",
        Key::LevelDebug => "Depuración",
        Key::LevelChipTooltip => {
            "Mostrar solo este nivel; el número cuenta los mensajes en la vista."
        }
        Key::ConsoleClearView => "Vaciar vista",
        Key::ConsoleClearTooltip => {
            "Oculta los mensajes actuales solo en esta vista. No borra el registro del navegador ni el de otros espacios."
        }
        Key::ConsoleRestoreView => "Mostrar ocultos",
        Key::CopyVisible => "Copiar",
        Key::CopyVisibleTooltip => "Copia como texto las filas visibles con los filtros actuales.",
        Key::CopyEntry => "Copiar registro",
        Key::ConsoleEmpty => "Sin mensajes de consola en este espacio.",
        Key::FilterNoMatch => "Ninguna fila coincide con el filtro.",
        Key::ConsoleCapture => {
            "Captura del motor desde la creación del espacio, máx. {n} mensajes."
        }
        Key::DroppedOld => "{n} antiguos descartados",
        Key::HiddenByClear => "{n} ocultos al vaciar",
        Key::JumpLatest => "Ir al último registro",
        Key::Truncated => "recortado por el motor",
        Key::NetworkFilterHint => "Filtrar por URL, método o tipo",
        Key::NetworkFailedOnly => "Solo fallidas",
        Key::NetworkFailedTooltip => "Errores de red y respuestas HTTP 4xx/5xx.",
        Key::NetworkSource => {
            "Datos del motor (CEF, no DevTools), máx. {n}: sin cuerpos; redirecciones y XHR sin completar pueden faltar."
        }
        Key::NetworkPending => "Pendiente",
        Key::NetworkEmpty => "Sin peticiones registradas en este espacio.",
        Key::NetworkFailedLabel => "Fallida",
        Key::ColMethod => "Método",
        Key::ColStatus => "Estado",
        Key::ColType => "Tipo",
        Key::ColUrl => "URL",
        Key::ColSize => "Tamaño",
        Key::ColTime => "Tiempo",
        Key::ColWhen => "Hora",
        Key::ColLevel => "Nivel",
        Key::ColMessage => "Mensaje",
        Key::ColOrigin => "Origen",
        Key::ColKind => "Tipo",
        Key::ColEvent => "Evento",
        Key::ActivityFilterHint => "Filtrar actividad",
        Key::ActivitySource => {
            "Registro del host (el mismo que el comando activity): comandos atendidos por socket, stdin o la ventana, sin parámetros, y eventos del motor con su hora."
        }
        Key::ActivityEmpty => "Sin actividad registrada para este espacio.",
        Key::KindCommand => "Comando",
        Key::KindNavigation => "Navegación",
        Key::KindDialog => "Diálogo",
        Key::KindPopup => "Ventana emergente",
        Key::KindDownload => "Descarga",
        Key::KindFileChooser => "Selector de archivos",
        Key::KindConsent => "Consentimiento",
        Key::ChannelSocket => "socket",
        Key::ChannelStdin => "stdin",
        Key::ChannelWindow => "ventana",
        Key::ChannelGroup => "grupo",
        Key::NavStart => "inicio",
        Key::NavCommit => "confirmada",
        Key::NavFinish => "completada",
        Key::NavFail => "fallida",
        Key::OutcomeOk => "Correcto",
        Key::OutcomeError => "Error",
        Key::DetailId => "ID",
        Key::DetailUrl => "URL",
        Key::DetailTitle => "Título",
        Key::DetailState => "Estado de la página",
        Key::DetailSecurity => "Seguridad",
        Key::DetailSecurityUnknown => "Sin datos de seguridad para esta URL.",
        Key::DetailViewport => "Viewport del navegador",
        Key::DetailScale => "Vista local",
        Key::DetailScaleNote => "Escala de la representación en Nautaz; no cambia la página.",
        Key::DetailScaleUnknown => "Sin frame dibujado",
        Key::DetailMemory => "Memoria",
        Key::DetailLease => "Agente (lease)",
        Key::DetailLeaseNone => "Sin lease activo",
        Key::DetailLeaseExpires => "caduca en {n} s",
        Key::DetailEmulation => "Emulación",
        Key::DetailEmulationNone => "Sin emulación",
        Key::DetailPolicies => "Políticas",
        Key::DetailRecording => "Grabación",
        Key::DetailRecordingOff => "Inactiva",
        Key::DetailProfile => "Perfil (aplicación)",
        Key::ProfileTemporary => "temporal",
        Key::ProfilePersistent => "persistente",
        Key::DetailOpener => "Abierto por el espacio",
        Key::DetailNavigation => "Navegación",
        Key::DetailDialog => "Diálogo abierto",
        Key::CopyValue => "Copiar {n}",
        Key::ShortcutsHeading => "Atajos de teclado",
        Key::PanelTooltip => {
            "{n}. Clic: seleccionar · doble clic en la cabecera: enfocar. No envía entrada a la página."
        }
        Key::TabSeo => "SEO",
        Key::TabPerformance => "Rendimiento",
        Key::FilesCount => "{n} archivos",
        Key::ActivityTruncated => "Se muestran las 500 entradas más recientes.",
        Key::Refresh => "Actualizar",
        Key::RefreshTooltip => "Volver a leer los datos de la página ahora",
        Key::SeoSourceBadge => "Datos de meta",
        Key::LabBadge => "Laboratorio (esta sesión)",
        Key::ReadAgo => "leído hace {n} s",
        Key::InsightsWaiting => "Se leerá cuando la página termine de cargar.",
        Key::LabHeading => "Core Web Vitals · laboratorio",
        Key::LabNote => {
            "Medidos en esta sesión por el comando metrics; umbrales de web.dev. No son datos de usuarios reales."
        }
        Key::InsightsHeading => "Hallazgos",
        Key::InsightsNote => {
            "Causas medidas en esta sesión por el comando insights, con el ahorro estimado solo cuando los datos lo permiten. No es una nota de Lighthouse: Nautaz señala causas, no puntúa la página."
        }
        Key::InsightsNone => "Ninguna regla salta en esta página.",
        Key::InsightsMore => "{n} hallazgos más: nautaz cli insights los lista todos.",
        Key::AttributionHeading => "Dónde se va el tiempo",
        Key::InsightSaves => "ahorro estimado {n}",
        Key::ShiftsCount => "{n} desplazamientos",
        Key::ShiftsOne => "1 desplazamiento",
        Key::PhaseLoadDelay => "Retraso de carga",
        Key::PhaseLoadTime => "Carga",
        Key::PhaseRenderDelay => "Retraso de render",
        Key::PhaseInputDelay => "Retraso de entrada",
        Key::PhaseProcessing => "Procesamiento",
        Key::PhasePresentation => "Presentación",
        Key::RuleLcpBreakdown => "Desglose del LCP",
        Key::RuleRenderBlocking => "Recursos que bloquean el render",
        Key::RuleDocumentLatency => "Latencia del documento",
        Key::RuleImageDelivery => "Imagen mayor que su caja",
        Key::RuleClsCulprits => "Elementos que desplazan el contenido",
        Key::RuleLongTasks => "Tareas largas por script",
        Key::RuleThirdParties => "Coste de terceros",
        Key::RuleCacheHeaders => "Caché corta en recursos estáticos",
        Key::HintLcpTtfb => {
            "Casi todo el LCP es esperar al documento: acelera la respuesta del servidor, cachea el HTML o quita redirecciones."
        }
        Key::HintLcpLoadDelay => {
            "El recurso del LCP empieza tarde: hazlo visible en el HTML, precárgalo o dale fetchpriority=\"high\", y no lo cargues en diferido."
        }
        Key::HintLcpLoadTime => {
            "El recurso del LCP tarda en descargarse: sirve una imagen más pequeña o mejor comprimida (tamaños adaptables, AVIF/WebP) desde un origen más cercano."
        }
        Key::HintLcpRenderDelay => {
            "El elemento del LCP se pinta tarde tras su recurso: reduce el CSS y los scripts que bloquean el render y las tareas largas del hilo principal."
        }
        Key::HintRenderBlocking => {
            "Este recurso bloquea el primer pintado: incrusta el CSS crítico y carga el resto con media/preload, o añade async/defer al script."
        }
        Key::HintDocumentLatency => {
            "El documento llega tarde: evita redirecciones, cachea o acelera la respuesta del servidor y comprime el HTML (gzip/br)."
        }
        Key::HintImageDelivery => {
            "La imagen es mayor que su caja: sirve un tamaño cercano al mostrado (srcset/sizes) en un formato moderno."
        }
        Key::HintClsCulprits => {
            "Este elemento se mueve después de mostrarse: resérvale el espacio (width/height, aspect-ratio, min-height) y no insertes contenido encima."
        }
        Key::HintLongTask => {
            "Este script mantiene ocupado el hilo principal: divide el trabajo (cede con scheduler.yield/setTimeout), aplázalo o pásalo a un worker."
        }
        Key::HintThirdParties => {
            "Un tercero cuesta bytes y tiempo del hilo principal: cárgalo cuando la página ya sea interactiva, usa una fachada o quítalo."
        }
        Key::HintCacheHeaders => {
            "Este archivo estático se vuelve a descargar en la próxima visita: sírvelo con un Cache-Control max-age largo (y un nombre de archivo versionado)."
        }
        Key::FieldHeading => "Datos de campo (CrUX)",
        Key::FieldNoKey => {
            "Sin NAUTAZ_CRUX_API_KEY configurada: no se consulta CrUX. Nunca se consulta automáticamente."
        }
        Key::FieldInternal => {
            "URL interna o local: CrUX no tiene datos de campo para ella y no se consulta."
        }
        Key::FieldAsk => "Consultar CrUX ({n})",
        Key::FieldAskTooltip => {
            "Pide a la API de CrUX el p75 de 28 días de usuarios reales de esta URL (petición de red con tu clave)."
        }
        Key::FieldPending => "Consultando CrUX…",
        Key::FieldNote => "Campo · p75 de 28 días · {n}",
        Key::NotAvailable => "No disponible",
        Key::SeoSummary => "Resumen",
        Key::CharsCount => "{n} caracteres",
        Key::SeoTitle => "Título",
        Key::SeoMissingTitle => "Sin título",
        Key::SeoDescription => "Descripción",
        Key::SeoMissingDescription => "Sin meta description",
        Key::SeoCanonical => "Canonical",
        Key::SeoMissingCanonical => "Sin canonical",
        Key::SeoIndexable => "Indexable",
        Key::SeoNotIndexable => "No indexable",
        Key::SeoIndexing => "Indexación",
        Key::SeoNoHeader => "Sin cabecera",
        Key::SeoLanguage => "Idioma (lang)",
        Key::SeoMissingLang => "Sin atributo lang",
        Key::SeoAlternates => "{n} alternativas",
        Key::SeoNoXDefault => "sin x-default",
        Key::SeoNone => "Ninguno",
        Key::SeoSocial => "Open Graph y Twitter",
        Key::SeoNoSocial => "Sin etiquetas og: ni twitter:",
        Key::SeoJsonLd => "JSON-LD · {n} bloques",
        Key::SeoInvalid => "inválido",
        Key::SeoNoType => "sin @type",
        Key::SeoHeadings => "Encabezados · {n} H1",
        Key::SeoEmptyHeading => "(vacío)",
        Key::SeoOutlineTruncated => "Esquema recortado.",
        Key::SeoImages => "Imágenes",
        Key::SeoImagesValue => "{n} imágenes · {next} sin alt",
        Key::SeoIssues => "Incidencias · {n}",
        Key::SeoHeuristicNote => {
            "Heurísticas de Nautaz (longitudes, etiquetas que faltan…), no reglas de los buscadores. robots.txt no se descarga."
        }
        Key::SeoNoIssues => "Ninguna incidencia heurística.",
        Key::RatingGood => "Bueno",
        Key::RatingNeedsImprovement => "Necesita mejora",
        Key::RatingPoor => "Deficiente",
        Key::VitalLcp => "Largest Contentful Paint: render del elemento más grande",
        Key::VitalCls => "Cumulative Layout Shift: estabilidad visual",
        Key::VitalInp => "Interaction to Next Paint: respuesta a la interacción",
        Key::VitalFcp => "First Contentful Paint: primer contenido pintado",
        Key::VitalTtfb => "Time to First Byte: respuesta del servidor",
        Key::ReasonNoInteraction => "Sin interacción todavía",
        Key::ReasonNotReported => "El motor no lo informó",
        Key::ReasonNoFieldData => "CrUX no tiene datos",
        Key::CoreVital => "Core Web Vital",
        Key::Diagnostic => "Diagnóstico",
        Key::ThresholdsTooltip => {
            "Bueno hasta el primer umbral, deficiente por encima del segundo (web.dev)."
        }
        Key::PerfNavigation => "Navegación",
        Key::PerfNavigationType => "Tipo",
        Key::PerfHeap => "Memoria JS",
        Key::PerfHeapUsed => "Heap usado / total",
        Key::PerfHeapNote => {
            "Heap de JavaScript de la página (Chrome), no la memoria del navegador."
        }
        Key::PerfResources => "Recursos",
        Key::PerfResourcesTotal => "Peticiones",
        Key::PerfRequests => "{n} peticiones",
        Key::PerfErrors => "{n} con error",
        Key::PerfResourcesNote => "Resumen del buffer de recursos de CEF (pestaña Red).",
        Key::PrefsTitle => "Ajustes",
        Key::PrefsClose => "Cerrar ajustes (Esc)",
        Key::PrefsAppearance => "Apariencia",
        Key::PrefsThemeTooltip => "Tema: {n}",
        Key::PrefsWindow => "Ventana · abrir en monitor",
        Key::PrefsView => "Vista",
        Key::PrefsSidebarCollapsed => "Lista de espacios plegada",
        Key::PrefsCursorHint => "El monitor bajo el puntero al arrancar",
        Key::PrefsPrimaryBadge => "Principal",
        Key::PrefsNextLaunch => "Se aplica al próximo inicio.",
        Key::PrefsMoveNow => "Mover ahora",
        Key::PrefsMoveNowTooltip => {
            "Mueve la ventana al monitor elegido sin esperar al próximo inicio"
        }
        Key::ShortcutInspector => "Mostrar u ocultar el inspector",
        Key::ShortcutTabs => "Pestañas del inspector",
        Key::ShortcutSidebar => "Plegar la lista de espacios",
        Key::ShortcutFocus => "Enfocar el espacio o volver",
        Key::ShortcutEscape => "Cerrar este panel o volver a la vista general",
        Key::ShortcutSpaces => "Espacio anterior o siguiente",
        Key::ShortcutTab => "Recorrer los controles",
        Key::ShortcutArrows => "Cambiar la opción o mover el divisor enfocado",
        Key::ShortcutPages => "El teclado nunca llega a las páginas observadas.",
        Key::CanopyGrid => "Cuadrícula",
        Key::CanopyPageRulers => "Reglas de página",
        Key::CanopyXray => "Rayos X",
        Key::CanopyBreakpoints => "Puntos de quiebre",
        Key::CanopyRulers => "Reglas (medidas)",
        Key::CanopyDrawings => "Dibujos y anotaciones",
        Key::CanopyMarks => "Marcas (resaltados)",
        Key::CanopyReference => "Referencia (maqueta)",
        Key::CanopyIndicator => "Canopy · {n}",
        Key::CanopyIndicatorTooltip => "Capas activas de Canopy: {n}",
        Key::CanopyMenuHeading => "Herramientas de diseño · Canopy",
        Key::CanopyContentHeading => "Contenido de agentes",
        Key::CanopyContentEmpty => "Sin marcar = vacía u oculta; márcala para mostrarla.",
        Key::CanopyClear => "Limpiar Canopy",
        Key::CanopyClearTooltip => {
            "Apaga las herramientas y borra reglas, dibujos y marcas de este espacio"
        }
        Key::CanopyErrorLease => {
            "Un agente tiene la concesión de este espacio; Canopy no se puede cambiar desde la ventana."
        }
        Key::CanopyErrorUnavailable => "Navegador no disponible.",
        Key::CanopyErrorGeneric => "No se pudo cambiar Canopy: {n}",
        Key::AboutTitle => "Acerca de",
        Key::AboutOpen => "Acerca de Nautaz Browser",
        Key::AboutClose => "Cerrar (Esc)",
        Key::AboutVersion => "Versión {n}",
        Key::AboutIncludes => "Incluye",
        Key::AboutAuthor => "Autor: {n}",
        Key::CanopyTagline => "Inspector web para diseñadores y desarrolladores.",
        Key::MitLicense => "Licencia MIT",
        Key::InstallInChrome => "Instalar en Chrome",
        Key::InstallInChromeTooltip => "Abre Chrome Web Store en tu navegador predeterminado",
        Key::OpenLinkFailed => "No se pudo abrir el navegador del sistema: {n}",
        Key::SessionMenuHeading => "Sesión del navegador",
        Key::SessionMenuNote => {
            "Conecta este espacio con las cookies de un perfil de tu navegador. Nunca se muestran sus valores."
        }
        Key::SessionSource => "Navegador y perfil",
        Key::SessionDefaultOption => "Predeterminado · {n}",
        Key::SessionDefaultMark => "predeterminado",
        Key::SessionLastUsedMark => "último usado",
        Key::SessionLoadingSources => "Buscando navegadores…",
        Key::SessionNoSources => {
            "No se encontró ningún navegador compatible (Chrome, Brave, Chromium, Edge, Vivaldi)."
        }
        Key::SessionDomains => "Dominios (separados por comas)",
        Key::SessionDomainsHint => "gumroad.com, github.com",
        Key::SessionAllDomains => "Todos los dominios",
        Key::SessionAllDomainsWarning => {
            "Importa todas las cookies del perfil: cada sitio donde tengas la sesión iniciada quedará conectado en este espacio. Los sitios sensibles (Google, bancos, correo…) quedan fuera salvo que marques su categoría; las cookies ligadas al dispositivo nunca se importan."
        }
        Key::SessionSignoutWarning => {
            "{n}: Google cerrará probablemente la sesión en el navegador de origen al verla también en Nautaz, y la copia de Nautaz puede dejar de funcionar. Usa un perfil menos crítico."
        }
        Key::SessionConfirm => "Entiendo el riesgo y quiero conectar",
        Key::SessionIncludeSession => "Incluir cookies de sesión (sin caducidad)",
        Key::SessionConnect => "Conectar",
        Key::SessionConnecting => "Conectando…",
        Key::SessionBlockedNoSource => "Elige un navegador y un perfil.",
        Key::SessionBlockedNoDomains => "Escribe al menos un dominio o marca «Todos los dominios».",
        Key::SessionBlockedInvalid => "Dominio no válido: {n}",
        Key::SessionBlockedTooMany => "Como máximo {n} dominios.",
        Key::SessionBlockedConfirm => "Confirma el aviso para conectar.",
        Key::SessionConnected => "Sesiones conectadas",
        Key::SessionNone => "Este espacio no tiene sesiones importadas.",
        Key::SessionDisconnect => "Desconectar",
        Key::SessionDisconnectTooltip => {
            "Borra de este espacio las cookies y el almacenamiento de esta importación; no toca el navegador ni el perfil de origen."
        }
        Key::SessionImportUnverified => {
            "Importar desde un navegador instalado aún no está verificado en este sistema. Inicia sesión a mano en un perfil de QA: la sesión se guarda y se reutiliza."
        }
        Key::SessionImportUnsupported => {
            "Importar desde un navegador instalado no está disponible en este sistema. Inicia sesión a mano en un perfil de QA: la sesión se guarda y se reutiliza."
        }
        Key::SessionImportPreview => {
            "Vista previa: importar en este sistema aún no está verificado (NAUTAZ_COOKIE_IMPORT_PREVIEW)."
        }
        Key::SessionOpenQaProfiles => "Abrir Perfiles de QA",
        Key::SessionAllDomainsShort => "todos los dominios",
        Key::SessionCookiesOne => "{n} cookie",
        Key::SessionCookiesMany => "{n} cookies",
        Key::SessionChipMany => "{n} sesiones",
        Key::SimulatedNetwork => "Red simulada",
        Key::SimulatedNetworkTooltip => {
            "Un agente intercepta la red de este espacio: {rules} reglas activas, {hits} peticiones respondidas o modificadas. Lo que ves puede no venir del servidor."
        }
        Key::SessionChipTooltip => "Sesiones importadas en este espacio:",
        Key::SessionCustomDir => "Carpeta",
        Key::SessionImported => "Conectado: {n}.",
        Key::SessionErrorKeyring => {
            "No se pudo leer la clave del llavero del sistema. Desbloquéalo y vuelve a intentarlo."
        }
        Key::SessionErrorSourceNotFound => "No se encontró ese navegador o su carpeta de datos.",
        Key::SessionErrorProfileNotFound => "No se encontró ese perfil.",
        Key::SessionErrorLimit => {
            "Este espacio ya tiene el máximo de sesiones; desconecta una antes."
        }
        Key::SessionErrorNoSource => "No hay navegador predeterminado: elige uno de la lista.",
        Key::SessionErrorDb => "No se pudieron leer las cookies del perfil.",
        Key::SessionErrorUnsupported => "Importar cookies no está disponible en esta plataforma.",
        Key::SessionErrorLease => {
            "Un agente tiene la concesión de este espacio; la sesión no se puede cambiar desde la ventana."
        }
        Key::SessionErrorGeneric => "No se pudo completar: {n}",
        Key::PrefsCookieDefault => "Perfil por defecto (sesiones)",
        Key::PrefsCookieAuto => "Automático",
        Key::PrefsCookieAutoHint => "Navegador del sistema y su último perfil usado",
        Key::PrefsCookieEffective => "En uso: {n}",
        Key::PrefsCookieOverride => "{n} sustituye a lo que elijas aquí mientras esté definido.",
        Key::PrefsCookieNone => "Ningún navegador compatible detectado.",
        Key::SessionViaAuto => "automático",
        Key::SessionViaStateFile => "archivo de estado",
        Key::SessionViaConfig => "guardado en Ajustes",
        Key::SessionViaExplicit => "elegido en la llamada",
        Key::SessionSensitiveHeading => {
            "Sitios sensibles: no se importan salvo que marques su categoría"
        }
        Key::SessionCategoryGoogle => "Google",
        Key::SessionCategoryMicrosoft => "Microsoft",
        Key::SessionCategoryApple => "Apple",
        Key::SessionCategorySocial => "Redes sociales",
        Key::SessionCategoryEmail => "Correo",
        Key::SessionCategoryIdentity => "Identidad y contraseñas",
        Key::SessionCategoryCommerce => "Compras y pagos",
        Key::SessionCategoryBanking => "Bancos",
        Key::SessionCategoryWarnGoogle => {
            "Google cierra la sesión en el navegador de origen al verla también en Nautaz."
        }
        Key::SessionCategoryWarnMicrosoft => {
            "El acceso condicional de Microsoft puede rechazar la copia o marcar el inicio de sesión."
        }
        Key::SessionCategoryWarnApple => {
            "Apple liga la sesión al dispositivo de confianza; puede rechazarla o avisar del acceso."
        }
        Key::SessionCategoryWarnSocial => {
            "Las redes sociales revisan sesiones desde otro cliente o IP y pueden cerrarla o bloquear la cuenta."
        }
        Key::SessionCategoryWarnEmail => {
            "El proveedor puede marcar la sesión y este espacio podrá leer y enviar correo."
        }
        Key::SessionCategoryWarnIdentity => {
            "Dan acceso a tus demás cuentas y pueden estar ligadas al dispositivo."
        }
        Key::SessionCategoryWarnCommerce => {
            "Pueden marcar la copia como fraude y este espacio podrá comprar o pagar."
        }
        Key::SessionCategoryWarnBanking => {
            "Los bancos ligan la sesión al dispositivo y pueden bloquear la cuenta."
        }
        Key::SessionSkippedSensitive => "Omitidas por ser sitios sensibles: {n}.",
        Key::SessionSkippedDeviceBound => {
            "Omitidas por estar ligadas al dispositivo (Cloudflare): {n}."
        }
        Key::ArtifactsSection => "Grabaciones y capturas",
        Key::ArtifactsScreenshots => "Capturas",
        Key::ArtifactsRecordings => "Grabaciones",
        Key::ArtifactsPdf => "PDF",
        Key::ArtifactsEvidence => "Evidencia",
        Key::ArtifactsBaselines => "Referencias visuales",
        Key::ArtifactsHar => "Archivos HAR",
        Key::ArtifactsTraces => "Trazas",
        Key::ArtifactsState => "Archivos de estado",
        Key::ArtifactsHeap => "Instantáneas del heap",
        Key::ArtifactsStateNote => "Guarda sesiones (cookies): nunca se borra sola.",
        Key::ArtifactsDataHeading => "Otros datos",
        Key::ArtifactsViaFlag => "Opción {n}",
        Key::ArtifactsViaEnv => "Variable {n}",
        Key::ArtifactsViaConfig => "Guardada en ajustes",
        Key::ArtifactsViaArtifacts => "Dentro de NAUTAZ_ARTIFACTS",
        Key::ArtifactsViaDefault => "Por defecto",
        Key::ArtifactsOverridden => "{n} sustituye a la carpeta guardada mientras esté definida.",
        Key::ArtifactsPathHint => "Ruta absoluta, p. ej. /home/tú/Vídeos",
        Key::ArtifactsApply => "Aplicar",
        Key::ArtifactsApplyTooltip => "Guardar esta carpeta; se usa desde ahora, sin reiniciar",
        Key::ArtifactsOpenFolder => "Abrir carpeta",
        Key::ArtifactsOpenTooltip => "Abrir en el gestor de archivos",
        Key::ArtifactsMissingFolder => "Aún no existe; se crea con el primer archivo.",
        Key::ArtifactsReset => "Restablecer",
        Key::ArtifactsResetTooltip => {
            "Olvidar la carpeta guardada y volver a la de por defecto ({n})"
        }
        Key::ArtifactsResetNothing => "No hay ninguna carpeta guardada",
        Key::ArtifactsLoading => "Leyendo carpetas…",
        Key::ArtifactsFormatHeading => "Formato de grabación por defecto",
        Key::ArtifactsFormatBuiltin => "Predeterminado · codificado por Nautaz",
        Key::ArtifactsFormatNative => "Codificado por Nautaz",
        Key::ArtifactsFormatFfmpeg => "Usa el ffmpeg del sistema",
        Key::ArtifactsFfmpegChecking => "Comprobando ffmpeg…",
        Key::ArtifactsFfmpegMissing => "No disponible: {n}",
        Key::ArtifactsErrorRelative => "Escribe una ruta absoluta (empieza por /).",
        Key::ArtifactsErrorParent => "La ruta no puede contener «..».",
        Key::ArtifactsErrorInvalid => "Carpeta no válida: {n}",
        Key::ArtifactsErrorRefused => "Nautaz no guarda en esa carpeta: {n}",
        Key::ArtifactsErrorUnwritable => "No se puede escribir en esa carpeta: {n}",
        Key::ArtifactsErrorConfig => "No se pudo guardar el ajuste: {n}",
        Key::ArtifactsErrorGeneric => "No se pudo completar: {n}",
        Key::ArtifactsErrorOpen => "No se pudo abrir la carpeta: {n}",
        Key::UploadsSection => "Archivos adjuntos",
        Key::UploadsIntro => {
            "Tamaño máximo de lo que un agente puede adjuntar con upload. Los archivos se leen del disco al enviarlos; 1 GB = 1024 MB."
        }
        Key::UploadsPerFile => "Por archivo",
        Key::UploadsTotal => "En total por envío",
        Key::UploadsSizeHint => "p. ej. 500 MB o 4 GB",
        Key::UploadsViaConfig => "Guardado en ajustes",
        Key::UploadsViaDefault => "Por defecto",
        Key::UploadsDefault => "Por defecto: {n} por archivo, {total} en total.",
        Key::UploadsApplyTooltip => {
            "Guardar estos límites; valen desde la próxima subida, sin reiniciar"
        }
        Key::UploadsResetTooltip => "Volver a los valores por defecto ({n})",
        Key::UploadsResetNothing => "Ya se usan los valores por defecto",
        Key::UploadsOverridden => "{n} sustituye al valor guardado mientras esté definida.",
        Key::UploadsErrorNumber => "Escribe un tamaño, p. ej. 500 MB o 4 GB.",
        Key::UploadsErrorRange => "Escribe un tamaño entre {n} y {max}.",
        Key::UploadsErrorBelowFile => "El total no puede ser menor que el límite por archivo.",
        Key::SettingsNavWindow => "Ventana",
        Key::SettingsNavSessions => "Sesiones",
        Key::SettingsNavData => "Datos y archivos",
        Key::SettingsNavAbout => "Acerca de Nautaz",
        Key::SettingsSearch => "Buscar",
        Key::SettingsSearchLabel => "Buscar en ajustes",
        Key::SettingsNoResults => "Sin resultados",
        Key::SettingsFoldersHeading => "Carpetas",
        Key::SettingsThemeHint => "«Sistema» sigue el tema del escritorio.",
        Key::SettingsLanguageHint => "Idioma de los controles de Nautaz. Las páginas no cambian.",
        Key::SettingsDistributionHint => "Cómo se reparten los espacios en la vista general.",
        Key::SettingsSidebarHint => "Ctrl+B la pliega o la despliega en cualquier momento.",
        Key::SettingsCookieHint => {
            "Navegador y perfil desde los que se importa la sesión al conectar."
        }
        Key::GroupCreate => "Grupo responsive",
        Key::GroupCreateTooltip => {
            "Abre tres espacios (móvil, tableta y escritorio) con los viewports guardados y los agrupa."
        }
        Key::GroupCreateNoRoom => "No caben tres espacios más: cierra {n} para crear el grupo.",
        Key::GroupCreating => "Creando el grupo…",
        Key::GroupError => "No se pudo crear el grupo: {n}",
        Key::GroupLabel => "Grupo",
        Key::GroupLeader => "Conductor",
        Key::GroupLeaderTooltip => {
            "Espacio conductor: si varios miembros se mueven a la vez, los demás siguen a este."
        }
        Key::GroupMemberTooltip => "Miembro del grupo {n}.",
        Key::GroupScrollOn => "Desplazamiento sincronizado",
        Key::GroupScrollOff => "Desplazamiento independiente",
        Key::GroupScrollTooltip => {
            "Al desplazar un miembro, los demás le siguen por un elemento ancla o, si no lo hay, en proporción. Solo el documento principal."
        }
        Key::GroupNavOn => "URL sincronizada",
        Key::GroupNavOff => "URL independiente",
        Key::GroupNavTooltip => {
            "Una navegación en un miembro se repite en los demás (respetando sus leases). Clics y texto se quedan en su espacio."
        }
        Key::GroupMode => "Modo",
        Key::GroupModeSynced => "Sincronizado",
        Key::GroupModeIndependent => "Independiente",
        Key::GroupModeTooltip => {
            "Sincronizado enciende el desplazamiento y la URL; Independiente devuelve el control a cada espacio."
        }
        Key::GroupDissolve => "Desagrupar",
        Key::GroupDissolveTooltip => "Deshace el grupo. Los espacios siguen abiertos.",
        Key::PresetMobile => "Móvil",
        Key::PresetTablet => "Tableta",
        Key::PresetDesktop => "Escritorio",
        Key::SettingsNavViewports => "Viewports",
        Key::ViewportsIntro => {
            "Medidas con las que «Grupo responsive» abre cada espacio. Se guardan para este usuario y valen también para los agentes."
        }
        Key::ViewportsWidth => "Ancho",
        Key::ViewportsHeight => "Alto",
        Key::ViewportsDpr => "DPR",
        Key::ViewportsTouch => "Táctil",
        Key::ViewportsSaved => "Guardado",
        Key::ViewportsDefault => "Por defecto: {n}",
        Key::ViewportsInvalid => "Ancho 240–3840, alto 200–2160 y DPR entre 0,5 y 4.",
        Key::ViewportsApplyTooltip => "Guarda estas medidas para los grupos nuevos.",
        Key::ViewportsResetTooltip => "Vuelve a las medidas por defecto de los tres viewports.",
        Key::ViewportsResetNothing => "Ya son las medidas por defecto.",
        Key::SettingsNavReports => "Informes",
        Key::ReportsBrandsKeyword => "Marcas de informe",
        Key::ReportsLogoKeyword => "Logotipo y colores",
        Key::ReportsLanguageKeyword => "Idioma del informe",
        Key::SettingsNavAgentGlow => "Actividad del agente",
        Key::GlowIntro => {
            "Un halo animado rodea la página mientras un agente controla el espacio. Solo se ve en esta ventana: nunca aparece en capturas, grabaciones ni evidencias."
        }
        Key::GlowEnabled => "Mostrar actividad del agente",
        Key::GlowEnabledHint => {
            "Se enciende cuando un agente actúa sobre el espacio y se apaga al recuperar el control."
        }
        Key::GlowComponentsHeading => "Componentes",
        Key::GlowHalo => "Halo luminoso",
        Key::GlowIntensity => "Intensidad",
        Key::GlowBlur => "Radio de desenfoque",
        Key::GlowSpread => "Extensión hacia el interior",
        Key::GlowDots => "Matriz de micropuntos",
        Key::GlowDotSize => "Tamaño de los puntos",
        Key::GlowDotSpacing => "Separación de los puntos",
        Key::GlowDotOpacity => "Opacidad de los puntos",
        Key::GlowDotOpacityOnLight => "Opacidad de los puntos en páginas claras",
        Key::GlowAdaptive => "Contraste según la página",
        Key::GlowAdaptiveHint => {
            "Sobre páginas claras, los puntos y las crestas del halo usan colores más oscuros."
        }
        Key::GlowLightThreshold => "Umbral de página clara",
        Key::GlowMotionHeading => "Movimiento",
        Key::GlowOrganic => "Movimiento orgánico",
        Key::GlowOrganicHint => "Desactivado: una sola onda regular a velocidad constante.",
        Key::GlowFlow => "Duración del recorrido",
        Key::GlowBreathing => "Duración de la respiración",
        Key::GlowFadeIn => "Transición de entrada",
        Key::GlowFadeOut => "Transición de salida",
        Key::GlowReducedMotion => "Respetar «Reducir movimiento» del sistema",
        Key::GlowReducedActive => {
            "El sistema pide reducir el movimiento: el halo queda quieto y solo se funde al entrar y salir."
        }
        Key::GlowColorsHeading => "Colores",
        Key::GlowColorPrimary => "Principal",
        Key::GlowColorSecondary => "Luminoso",
        Key::GlowColorAmbient => "Ambiental",
        Key::GlowColorDots => "Micropuntos",
        Key::GlowColorHighlight => "Máxima luminosidad",
        Key::GlowColorDotsOnLight => "Puntos sobre páginas claras",
        Key::GlowColorInvalid => "Escribe un color #RRGGBB",
        Key::GlowReset => "Restablecer valores",
        Key::GlowFileHint => {
            "También se edita en {n}, objeto agent_activity_glow: los cambios se aplican al guardar el archivo."
        }
        Key::GlowUnavailable => "No disponible en este equipo: {n}",
    }
}

fn en(key: Key) -> &'static str {
    match key {
        Key::SettingsNavUpdates => "Updates",
        Key::UpdatesKeyword => "Check for a new version",
        Key::SettingsNavEngines => "Web engines",
        Key::EnginesKeywordBrowsers => "Chromium Firefox WebKit Servo",
        Key::EnginesKeywordInstall => "Install engine",
        Key::EnginesKeywordDefault => "Default engine",
        Key::SettingsNavCredentials => "Credentials",
        Key::CredentialsKeywordPassword => "Password",
        Key::CredentialsKeywordTotp => "TOTP two-factor",
        Key::CredentialsKeywordSignIn => "Sign in",
        Key::KindLogin => "Sign-in",
        Key::KindHandoff => "Handoff",
        Key::HandoffKeyword => "Handoff system notification",
        Key::ConnectionsId => "Session {n}",
        Key::SettingsNavAgents => "Agents",
        Key::SettingsNavProfiles => "QA profiles",
        Key::AgentsHint => {
            "Clients that sent commands to this window. Each client states its own name: it helps you recognize it and grants nothing. A space's lease remains the only authority."
        }
        Key::AgentsEmpty => "No client has connected yet.",
        Key::AgentsPause => "Pause",
        Key::AgentsResume => "Resume",
        Key::AgentsRevoke => "Revoke",
        Key::AgentsRevokeConfirm => {
            "Revoke “{n}”? All its commands are refused until the client reconnects or, if you restart Nautaz, until you resume it."
        }
        Key::AgentsPausedNote => "Paused: it can read, but its changes are refused with no effect.",
        Key::AgentsEarlierRun => {
            "Stopped before Nautaz restarted: it applies to every session of this agent until you resume it."
        }
        Key::AgentsRequests => "{n} commands",
        Key::AgentsRequestsOne => "{n} command",
        Key::AgentsRejected => "refused: {n}",
        Key::AgentsInFlight => "{n} running: pausing does not stop it, it ends on its own",
        Key::AgentsAfterPause => "{n} running when paused",
        Key::AgentsAfterRevoke => "{n} running when revoked",
        Key::AppliedFull => "fully applied",
        Key::AppliedPartial => "partly applied",
        Key::AppliedNone => "not applied",
        Key::AppliedSteps => "steps: {n} of {m}",
        Key::AppliedSpace => "space {n}",
        Key::ConnectionActive => "Active",
        Key::ConnectionPaused => "Paused",
        Key::ConnectionRevoked => "Revoked",
        Key::ViaMcp => "MCP",
        Key::ViaCli => "CLI",
        Key::ViaGherkin => "Gherkin",
        Key::AgeSeconds => "{n} s ago",
        Key::AgeMinutes => "{n} min ago",
        Key::AgeHours => "{n} h ago",
        Key::ActorTooltip => "Last change: {n}",
        Key::ActorNoAuthority => "The client states its own name; it grants nothing.",
        Key::ActivityFromAll => "All sources",
        Key::ActivityFromLabel => "Source",
        Key::ProfilesHint => {
            "Profiles with their own sign-in, kept between sessions. A profile opens in one space at a time."
        }
        Key::ProfilesSteps => {
            "To sign in: open a space on the profile, turn on “Manual control” in its “…” menu, sign in to the site and close the space to save it."
        }
        Key::ProfilesEmpty => "No QA profiles yet.",
        Key::ProfilesNameLabel => "Profile name",
        Key::ProfilesNameRule => "Lowercase letters, digits, - and _ (up to 40).",
        Key::ProfilesCreate => "Create profile",
        Key::ProfilesOpen => "Open space",
        Key::ProfilesDelete => "Delete",
        Key::ProfilesDeleteConfirm => "Delete “{n}” and its sign-in? This cannot be undone.",
        Key::ProfilesInUse => "Open in a space",
        Key::ProfilesBusyElsewhere => "In use by another Nautaz process",
        Key::ProfilesNeverUsed => "Never used",
        Key::ProfilesLastUsed => "Last used: {n}",
        Key::ProfileChip => "QA profile: {n}",
        Key::ConfirmCancel => "Cancel",
        Key::MenuManualControl => "Manual control",
        Key::MenuManualControlHint => "Your clicks and keys go to this page. Esc to leave.",
        Key::MenuManualControlOff => "Leave manual control",
        Key::MenuCloseSpace => "Close space",
        Key::ManualControlBanner => "Manual control · Esc to leave",
        Key::Descriptor => "The browser your agents can control",
        Key::Workspaces => "Workspaces",
        Key::ActiveSpacesOne => "{n} active space",
        Key::ActiveSpacesMany => "{n} active spaces",
        Key::SpaceTitle => "Space {n}",
        Key::EmptyTitle => "The next move is your agent's.",
        Key::EmptyBody => "Create a space through the JSONL protocol to observe its page.",
        Key::NoFrame => "No frame yet",
        Key::EngineStill => "{n} · last capture, not live",
        Key::EngineNoPicture => {
            "{n} does not show the page live here. You will see the last capture an agent asks for."
        }
        Key::EngineNoTools => "This information is not available in {n} spaces.",
        Key::EngineMenuNote => "{n} has no manual control, sessions, credentials or Canopy.",
        Key::NoUrl => "No URL",
        Key::AgentCursor => "Agent",
        Key::PhaseCreated => "Created",
        Key::PhaseLoading => "Loading",
        Key::PhaseLoaded => "Loaded",
        Key::PhaseFailed => "Error",
        Key::PhaseCrashed => "Renderer crashed",
        Key::PhaseClosing => "Closing",
        Key::PhaseClosed => "Closed",
        Key::ThemeSystem => "System",
        Key::ThemeLight => "Light",
        Key::ThemeDark => "Dark",
        Key::ThemeTooltip => "Theme: {n}. Click to switch to {next}.",
        Key::ThemeForced => "Forced",
        Key::ThemeForcedTooltip => "Theme: {n}. Forced by NAUTAZ_THEME; the control is locked.",
        Key::LanguageTooltip => "Interface language",
        Key::LanguageSpanish => "Spanish",
        Key::LanguageEnglish => "English",
        Key::LanguageSystemShort => "Auto",
        Key::LanguageSystemSpanish => "System (Spanish)",
        Key::LanguageSystemEnglish => "System (English)",
        Key::RestoreTooltip => "Back to the grid (Esc or double-click the header)",
        Key::BackgroundRunning => "{n} in the background, not paused",
        Key::Recording => "Recording",
        Key::MemoryNotAvailable => "RAM not available",
        Key::MemoryShared => "Process RAM {n}",
        Key::MemoryStale => "{n} · stale",
        Key::MemoryScope => {
            "Scope: the processes of this space (main page and cross-origin iframes). Not the JavaScript heap."
        }
        Key::MemorySharedWith => {
            "Process shared with {n} other space(s): the figure is the whole process RAM and the total does not count it twice."
        }
        Key::MemoryMetricPss => "Metric: PSS (shared pages are split between processes).",
        Key::MemoryMetricRss => "Metric: RSS (shared pages count in every process).",
        Key::MemoryMetricMixed => "Metric: mixed PSS and RSS.",
        Key::MemoryMeasuredAgo => "Measured {n} s ago.",
        Key::MemoryStaleNote => "Stale: sampling has not been refreshed.",
        Key::MemoryLastMeasured => "Last measured {n} s ago:",
        Key::MemoryReasonNotMeasured => "Not measured yet.",
        Key::MemoryReasonUnsupported => "This platform does not measure memory.",
        Key::MemoryReasonNoProcess => {
            "No measured process hosts this space (renderer gone or not created yet)."
        }
        Key::AppMemory => "Total RAM {n}",
        Key::AppMemoryNotAvailable => "Total RAM not available",
        Key::AppMemoryTooltip => {
            "Every Nautaz process measured once: browser, GPU, network/utility and renderers (processes: {n})."
        }
        Key::AppMemoryUnattributed => "Renderers without a space (Chromium spare): {n}.",
        Key::MemoryTypeBrowser => "browser",
        Key::MemoryTypeRenderer => "renderer",
        Key::MemoryTypeGpu => "GPU",
        Key::MemoryTypeUtility => "utility",
        Key::MemoryTypeZygote => "zygote",
        Key::MemoryTypeOther => "other",
        Key::MonitorMenuTitle => "Open on monitor",
        Key::MonitorCursor => "Where the cursor is",
        Key::MonitorPrimary => "primary",
        Key::MonitorPrimaryChoice => "Primary monitor",
        Key::MonitorTooltip => {
            "Open on monitor: {n}. Saved for the next launch; choosing a monitor also moves the window now."
        }
        Key::MonitorOverride => {
            "This launch is set by {n}; your choice applies when it is not used."
        }
        Key::MonitorMissing => "{n} (not connected)",
        Key::BreadcrumbOverview => "Overview",
        Key::BreadcrumbFocus => "Focus",
        Key::ObserveOnly => "Observation only",
        Key::ObserveOnlyTooltip => {
            "Clicks, keys and wheel on the views never reach the pages: the agent keeps control."
        }
        Key::ControlSocket => "Socket listening",
        Key::ControlSocketTooltip => {
            "This process serves `nautaz cli` and MCP on its socket. Each request opens its own connection, so there is no client count."
        }
        Key::ControlStdin => "stdin control",
        Key::ControlStdinTooltip => {
            "The process takes JSONL commands on stdin; there is no socket."
        }
        Key::ControlNone => "No control channel",
        Key::ControlNoneTooltip => {
            "stdin is closed and there is no socket: the window only observes the existing spaces."
        }
        Key::Settings => "Settings",
        Key::SettingsTheme => "Theme",
        Key::SettingsLanguage => "Language",
        Key::SpacesHeading => "Spaces",
        Key::CollapseSidebar => "Collapse the space list (Ctrl+B)",
        Key::ExpandSidebar => "Expand the space list (Ctrl+B)",
        Key::FilterHint => "Filter spaces…",
        Key::FilterEmpty => "No space matches",
        Key::Resources => "Resources",
        Key::SidebarSplitter => "Width of the space list (arrow keys adjust it)",
        Key::AgentTooltip => "Agent: {n} (owner of the space lease)",
        Key::SelectTooltip => "Select; double-click to focus. The session is not touched.",
        Key::Overview => "Overview",
        Key::OverviewTooltip => "Show every space again (Esc). Sessions do not change.",
        Key::Focus => "Focus",
        Key::FocusTooltip => "Enlarge the selected space (Ctrl+Shift+F); the others keep running.",
        Key::FocusNeedsSelection => "Select a space to focus it.",
        Key::Distribution => "Layout",
        Key::DistributionAuto => "Automatic",
        Key::DistributionGrid => "Grid",
        Key::DistributionMixed => "Mixed",
        Key::DistributionTooltip => {
            "Automatic uses mixed when portrait and landscape viewports coexist. Mixed keeps a column for portrait ones."
        }
        Key::FitView => "Fit",
        Key::FitTooltip => {
            "Local scale so each page fits its panel. The browser viewport does not change."
        }
        Key::ActualSize => "100 %",
        Key::ActualSizeTooltip => {
            "Actual size with local scrolling; the wheel scrolls the view, not the page."
        }
        Key::ViewScale => "View {n} %",
        Key::PageNoPage => "No page",
        Key::ViewportMobile => "Mobile viewport",
        Key::EmulationMobile => "Mobile emulation",
        Key::ViewportMobileTooltip => {
            "Only the viewport size changes; there is no user agent and touch emulation."
        }
        Key::EmulationMobileTooltip => "The agent applied real emulation: user agent and touch.",
        Key::FocusSpace => "Focus {n} (or double-click the header). The others keep running.",
        Key::SpaceMenu => "More actions for {n}",
        Key::CopyUrl => "Copy URL",
        Key::CopyId => "Copy ID",
        Key::CopyUrlTooltip => "Click to copy the full URL.",
        Key::BrowserViewport => "Browser viewport",
        Key::BrowserViewportNote => {
            "The agent uses it and it affects the page layout. It only changes through the `viewport` or `layout fitViewport` commands (with lease). \"View\" is only the local scale."
        }
        Key::SpaceIdLabel => "ID {n}",
        Key::MemoryHeading => "Memory",
        Key::ColumnSplitter => "Column splitter (arrow keys adjust it)",
        Key::RowSplitter => "Row splitter (arrow keys adjust it)",
        Key::SideSplitter => "Portrait column splitter (arrow keys adjust it)",
        Key::AgentsOne => "{n} agent with a lease",
        Key::AgentsMany => "{n} agents with a lease",
        Key::AgentsTooltip => {
            "Unique owners of active leases. Connections without a lease are not identified or counted."
        }
        Key::MemoryUpdated => "Memory measured {n} s ago",
        Key::SpacesOne => "{n} space",
        Key::SpacesMany => "{n} spaces",
        Key::SecuritySecure => "Secure connection: HTTPS with a certificate Chromium accepts.",
        Key::SecurityCertificate => {
            "Certificate problem: Chromium does not accept this site's certificate."
        }
        Key::SecurityMixed => "HTTPS with insecure content loaded on the page.",
        Key::SecurityNotSecureHttps => {
            "HTTPS, but Chromium does not consider the connection secure."
        }
        Key::SecurityInsecure => "Not secure",
        Key::SecurityInsecureTooltip => {
            "Unencrypted HTTP: what the page sends can be read on the network."
        }
        Key::SecurityLocal => "Local connection to this machine (HTTP that stays on it).",
        Key::SecurityNeutral => "Page without a network connection (about:, data:, file:…).",
        Key::Inspector => "Inspector",
        Key::InspectorTooltip => "Show or hide the inspector of the selected space (Ctrl+J).",
        Key::InspectorClose => "Close the inspector (Ctrl+J). Logs keep being captured.",
        Key::InspectorCollapse => "Collapse the inspector",
        Key::InspectorExpand => "Expand the inspector",
        Key::InspectorSplitter => "Inspector height (up/down arrows)",
        Key::InspectorNoSelection => "Select a space in the list or the mosaic to inspect it.",
        Key::InspectorInspecting => "Inspecting {n}",
        Key::TabConsole => "Console",
        Key::TabNetwork => "Network",
        Key::TabActivity => "Activity",
        Key::TabDetails => "Details",
        Key::TabTooltip => "Inspector tab {n} (Ctrl+1–6)",
        Key::OpenConsole => "Open the console of {n}",
        Key::ConsoleFilterHint => "Filter messages",
        Key::LevelAll => "All",
        Key::LevelErrors => "Errors",
        Key::LevelWarnings => "Warnings",
        Key::LevelError => "Error",
        Key::LevelWarning => "Warning",
        Key::LevelInfo => "Info",
        Key::LevelLog => "Log",
        Key::LevelDebug => "Debug",
        Key::LevelChipTooltip => "Show only this level; the number counts the messages in view.",
        Key::ConsoleClearView => "Clear view",
        Key::ConsoleClearTooltip => {
            "Hides the current messages in this view only. It does not clear the browser log or other spaces."
        }
        Key::ConsoleRestoreView => "Show hidden",
        Key::CopyVisible => "Copy",
        Key::CopyVisibleTooltip => "Copies the visible rows, with the current filters, as text.",
        Key::CopyEntry => "Copy entry",
        Key::ConsoleEmpty => "No console messages in this space.",
        Key::FilterNoMatch => "No row matches the filter.",
        Key::ConsoleCapture => "Engine capture since the space was created, at most {n} messages.",
        Key::DroppedOld => "{n} older dropped",
        Key::HiddenByClear => "{n} hidden by clear",
        Key::JumpLatest => "Go to the latest entry",
        Key::Truncated => "truncated by the engine",
        Key::NetworkFilterHint => "Filter by URL, method or type",
        Key::NetworkFailedOnly => "Failed only",
        Key::NetworkFailedTooltip => "Network errors and HTTP 4xx/5xx responses.",
        Key::NetworkSource => {
            "Engine data (CEF, not DevTools), at most {n}: no bodies; redirects and unfinished XHR may be missing."
        }
        Key::NetworkPending => "Pending",
        Key::NetworkEmpty => "No requests recorded in this space.",
        Key::NetworkFailedLabel => "Failed",
        Key::ColMethod => "Method",
        Key::ColStatus => "Status",
        Key::ColType => "Type",
        Key::ColUrl => "URL",
        Key::ColSize => "Size",
        Key::ColTime => "Time",
        Key::ColWhen => "Time",
        Key::ColLevel => "Level",
        Key::ColMessage => "Message",
        Key::ColOrigin => "Source",
        Key::ColKind => "Kind",
        Key::ColEvent => "Event",
        Key::ActivityFilterHint => "Filter activity",
        Key::ActivitySource => {
            "The host's log (the same as the activity command): commands answered over the socket, stdin or the window, without parameters, and engine events with their time."
        }
        Key::ActivityEmpty => "No activity recorded for this space.",
        Key::KindCommand => "Command",
        Key::KindNavigation => "Navigation",
        Key::KindDialog => "Dialog",
        Key::KindPopup => "Popup",
        Key::KindDownload => "Download",
        Key::KindFileChooser => "File chooser",
        Key::KindConsent => "Consent",
        Key::ChannelSocket => "socket",
        Key::ChannelStdin => "stdin",
        Key::ChannelWindow => "window",
        Key::ChannelGroup => "group",
        Key::NavStart => "start",
        Key::NavCommit => "commit",
        Key::NavFinish => "finished",
        Key::NavFail => "failed",
        Key::OutcomeOk => "OK",
        Key::OutcomeError => "Error",
        Key::DetailId => "ID",
        Key::DetailUrl => "URL",
        Key::DetailTitle => "Title",
        Key::DetailState => "Page state",
        Key::DetailSecurity => "Security",
        Key::DetailSecurityUnknown => "No security data for this URL.",
        Key::DetailViewport => "Browser viewport",
        Key::DetailScale => "Local view",
        Key::DetailScaleNote => {
            "Scale of the representation in Nautaz; it does not change the page."
        }
        Key::DetailScaleUnknown => "No frame drawn",
        Key::DetailMemory => "Memory",
        Key::DetailLease => "Agent (lease)",
        Key::DetailLeaseNone => "No active lease",
        Key::DetailLeaseExpires => "expires in {n} s",
        Key::DetailEmulation => "Emulation",
        Key::DetailEmulationNone => "No emulation",
        Key::DetailPolicies => "Policies",
        Key::DetailRecording => "Recording",
        Key::DetailRecordingOff => "Off",
        Key::DetailProfile => "Profile (application)",
        Key::ProfileTemporary => "temporary",
        Key::ProfilePersistent => "persistent",
        Key::DetailOpener => "Opened by space",
        Key::DetailNavigation => "Navigation",
        Key::DetailDialog => "Open dialog",
        Key::CopyValue => "Copy {n}",
        Key::ShortcutsHeading => "Keyboard shortcuts",
        Key::PanelTooltip => {
            "{n}. Click: select · double-click the header: focus. No input reaches the page."
        }
        Key::TabSeo => "SEO",
        Key::TabPerformance => "Performance",
        Key::FilesCount => "{n} files",
        Key::ActivityTruncated => "Showing the latest 500 entries.",
        Key::Refresh => "Refresh",
        Key::RefreshTooltip => "Read the page data again now",
        Key::SeoSourceBadge => "meta data",
        Key::LabBadge => "Lab (this session)",
        Key::ReadAgo => "read {n} s ago",
        Key::InsightsWaiting => "Read once the page finishes loading.",
        Key::LabHeading => "Core Web Vitals · lab",
        Key::LabNote => {
            "Measured in this session by the metrics command; web.dev thresholds. Not real-user data."
        }
        Key::InsightsHeading => "Findings",
        Key::InsightsNote => {
            "Causes measured in this session by the insights command, with an estimated saving only when the data give one. Not a Lighthouse score: Nautaz names causes, it does not grade the page."
        }
        Key::InsightsNone => "No rule fires on this page.",
        Key::InsightsMore => "{n} more findings: nautaz cli insights lists them all.",
        Key::AttributionHeading => "Where the time goes",
        Key::InsightSaves => "estimated saving {n}",
        Key::ShiftsCount => "{n} shifts",
        Key::ShiftsOne => "1 shift",
        Key::PhaseLoadDelay => "Load delay",
        Key::PhaseLoadTime => "Load",
        Key::PhaseRenderDelay => "Render delay",
        Key::PhaseInputDelay => "Input delay",
        Key::PhaseProcessing => "Processing",
        Key::PhasePresentation => "Presentation",
        Key::RuleLcpBreakdown => "LCP breakdown",
        Key::RuleRenderBlocking => "Render-blocking resources",
        Key::RuleDocumentLatency => "Document latency",
        Key::RuleImageDelivery => "Oversized image",
        Key::RuleClsCulprits => "Layout shift culprits",
        Key::RuleLongTasks => "Long tasks by script",
        Key::RuleThirdParties => "Third-party cost",
        Key::RuleCacheHeaders => "Short cache lifetime",
        Key::HintLcpTtfb => nautaz_protocol::InsightHint::LcpTtfb.en(),
        Key::HintLcpLoadDelay => nautaz_protocol::InsightHint::LcpLoadDelay.en(),
        Key::HintLcpLoadTime => nautaz_protocol::InsightHint::LcpLoadTime.en(),
        Key::HintLcpRenderDelay => nautaz_protocol::InsightHint::LcpRenderDelay.en(),
        Key::HintRenderBlocking => nautaz_protocol::InsightHint::RenderBlocking.en(),
        Key::HintDocumentLatency => nautaz_protocol::InsightHint::DocumentLatency.en(),
        Key::HintImageDelivery => nautaz_protocol::InsightHint::ImageDelivery.en(),
        Key::HintClsCulprits => nautaz_protocol::InsightHint::ClsCulprits.en(),
        Key::HintLongTask => nautaz_protocol::InsightHint::LongTask.en(),
        Key::HintThirdParties => nautaz_protocol::InsightHint::ThirdParties.en(),
        Key::HintCacheHeaders => nautaz_protocol::InsightHint::CacheHeaders.en(),
        Key::FieldHeading => "Field data (CrUX)",
        Key::FieldNoKey => {
            "NAUTAZ_CRUX_API_KEY is not set: CrUX is not queried. It is never queried automatically."
        }
        Key::FieldInternal => {
            "Internal or local URL: CrUX has no field data for it and is not queried."
        }
        Key::FieldAsk => "Query CrUX ({n})",
        Key::FieldAskTooltip => {
            "Asks the CrUX API for the 28-day p75 of real users of this URL (network request with your key)."
        }
        Key::FieldPending => "Querying CrUX…",
        Key::FieldNote => "Field · 28-day p75 · {n}",
        Key::NotAvailable => "Not available",
        Key::SeoSummary => "Summary",
        Key::CharsCount => "{n} characters",
        Key::SeoTitle => "Title",
        Key::SeoMissingTitle => "No title",
        Key::SeoDescription => "Description",
        Key::SeoMissingDescription => "No meta description",
        Key::SeoCanonical => "Canonical",
        Key::SeoMissingCanonical => "No canonical",
        Key::SeoIndexable => "Indexable",
        Key::SeoNotIndexable => "Not indexable",
        Key::SeoIndexing => "Indexing",
        Key::SeoNoHeader => "No header",
        Key::SeoLanguage => "Language (lang)",
        Key::SeoMissingLang => "No lang attribute",
        Key::SeoAlternates => "{n} alternates",
        Key::SeoNoXDefault => "no x-default",
        Key::SeoNone => "None",
        Key::SeoSocial => "Open Graph and Twitter",
        Key::SeoNoSocial => "No og: or twitter: tags",
        Key::SeoJsonLd => "JSON-LD · {n} blocks",
        Key::SeoInvalid => "invalid",
        Key::SeoNoType => "no @type",
        Key::SeoHeadings => "Headings · {n} H1",
        Key::SeoEmptyHeading => "(empty)",
        Key::SeoOutlineTruncated => "Outline truncated.",
        Key::SeoImages => "Images",
        Key::SeoImagesValue => "{n} images · {next} without alt",
        Key::SeoIssues => "Issues · {n}",
        Key::SeoHeuristicNote => {
            "Nautaz heuristics (lengths, missing tags…), not search-engine rules. robots.txt is never fetched."
        }
        Key::SeoNoIssues => "No heuristic issues.",
        Key::RatingGood => "Good",
        Key::RatingNeedsImprovement => "Needs improvement",
        Key::RatingPoor => "Poor",
        Key::VitalLcp => "Largest Contentful Paint: largest element rendered",
        Key::VitalCls => "Cumulative Layout Shift: visual stability",
        Key::VitalInp => "Interaction to Next Paint: responsiveness",
        Key::VitalFcp => "First Contentful Paint: first content painted",
        Key::VitalTtfb => "Time to First Byte: server response",
        Key::ReasonNoInteraction => "No interaction yet",
        Key::ReasonNotReported => "Not reported by the engine",
        Key::ReasonNoFieldData => "CrUX has no data",
        Key::CoreVital => "Core Web Vital",
        Key::Diagnostic => "Diagnostic",
        Key::ThresholdsTooltip => {
            "Good up to the first threshold, poor above the second (web.dev)."
        }
        Key::PerfNavigation => "Navigation",
        Key::PerfNavigationType => "Type",
        Key::PerfHeap => "JS memory",
        Key::PerfHeapUsed => "Heap used / total",
        Key::PerfHeapNote => "The page's JavaScript heap (Chrome), not the browser's memory.",
        Key::PerfResources => "Resources",
        Key::PerfResourcesTotal => "Requests",
        Key::PerfRequests => "{n} requests",
        Key::PerfErrors => "{n} failed",
        Key::PerfResourcesNote => "Summary of the CEF resource buffer (Network tab).",
        Key::PrefsTitle => "Settings",
        Key::PrefsClose => "Close settings (Esc)",
        Key::PrefsAppearance => "Appearance",
        Key::PrefsThemeTooltip => "Theme: {n}",
        Key::PrefsWindow => "Window · open on monitor",
        Key::PrefsView => "View",
        Key::PrefsSidebarCollapsed => "Space list collapsed",
        Key::PrefsCursorHint => "The monitor under the pointer at launch",
        Key::PrefsPrimaryBadge => "Primary",
        Key::PrefsNextLaunch => "Applies at the next launch.",
        Key::PrefsMoveNow => "Move now",
        Key::PrefsMoveNowTooltip => "Moves the window to the chosen monitor now",
        Key::ShortcutInspector => "Show or hide the inspector",
        Key::ShortcutTabs => "Inspector tabs",
        Key::ShortcutSidebar => "Collapse the space list",
        Key::ShortcutFocus => "Focus the space or return",
        Key::ShortcutEscape => "Close this panel or back to overview",
        Key::ShortcutSpaces => "Previous or next space",
        Key::ShortcutTab => "Move through the controls",
        Key::ShortcutArrows => "Change the option or move the focused divider",
        Key::ShortcutPages => "The keyboard never reaches the observed pages.",
        Key::CanopyGrid => "Grid",
        Key::CanopyPageRulers => "Page rulers",
        Key::CanopyXray => "X-Ray",
        Key::CanopyBreakpoints => "Breakpoints",
        Key::CanopyRulers => "Rulers (measurements)",
        Key::CanopyDrawings => "Drawings and annotations",
        Key::CanopyMarks => "Marks (highlights)",
        Key::CanopyReference => "Reference (mockup)",
        Key::CanopyIndicator => "Canopy · {n}",
        Key::CanopyIndicatorTooltip => "Active Canopy layers: {n}",
        Key::CanopyMenuHeading => "Design tools · Canopy",
        Key::CanopyContentHeading => "Agent content",
        Key::CanopyContentEmpty => "Unchecked = empty or hidden; check it to show it.",
        Key::CanopyClear => "Clear Canopy",
        Key::CanopyClearTooltip => {
            "Turns the tools off and removes rulers, drawings and marks in this space"
        }
        Key::CanopyErrorLease => {
            "An agent holds this space's lease; Canopy cannot be changed from the window."
        }
        Key::CanopyErrorUnavailable => "Browser unavailable.",
        Key::CanopyErrorGeneric => "Could not change Canopy: {n}",
        Key::AboutTitle => "About",
        Key::AboutOpen => "About Nautaz Browser",
        Key::AboutClose => "Close (Esc)",
        Key::AboutVersion => "Version {n}",
        Key::AboutIncludes => "Includes",
        Key::AboutAuthor => "Author: {n}",
        Key::CanopyTagline => "Web inspector for designers and developers.",
        Key::MitLicense => "MIT License",
        Key::InstallInChrome => "Install in Chrome",
        Key::InstallInChromeTooltip => "Opens the Chrome Web Store in your default browser",
        Key::OpenLinkFailed => "Could not open the system browser: {n}",
        Key::SessionMenuHeading => "Browser session",
        Key::SessionMenuNote => {
            "Connect this space to the cookies of one of your browser profiles. Their values are never shown."
        }
        Key::SessionSource => "Browser and profile",
        Key::SessionDefaultOption => "Default · {n}",
        Key::SessionDefaultMark => "default",
        Key::SessionLastUsedMark => "last used",
        Key::SessionLoadingSources => "Looking for browsers…",
        Key::SessionNoSources => {
            "No supported browser found (Chrome, Brave, Chromium, Edge, Vivaldi)."
        }
        Key::SessionDomains => "Domains (comma-separated)",
        Key::SessionDomainsHint => "gumroad.com, github.com",
        Key::SessionAllDomains => "All domains",
        Key::SessionAllDomainsWarning => {
            "Imports every cookie of the profile: each site you are signed in to becomes signed in in this space. Sensitive sites (Google, banks, email…) are left out unless you tick their category; device-bound cookies are never imported."
        }
        Key::SessionSignoutWarning => {
            "{n}: Google will likely sign the session out in the source browser once it sees it in Nautaz too, and the Nautaz copy may stop working. Use a less critical profile."
        }
        Key::SessionConfirm => "I understand the risk and want to connect",
        Key::SessionIncludeSession => "Include session cookies (no expiry)",
        Key::SessionConnect => "Connect",
        Key::SessionConnecting => "Connecting…",
        Key::SessionBlockedNoSource => "Choose a browser and a profile.",
        Key::SessionBlockedNoDomains => "Type at least one domain or tick “All domains”.",
        Key::SessionBlockedInvalid => "Invalid domain: {n}",
        Key::SessionBlockedTooMany => "At most {n} domains.",
        Key::SessionBlockedConfirm => "Confirm the warning to connect.",
        Key::SessionConnected => "Connected sessions",
        Key::SessionNone => "This space has no imported sessions.",
        Key::SessionDisconnect => "Disconnect",
        Key::SessionDisconnectTooltip => {
            "Deletes this import's cookies and storage from this space. The source browser and profile are not touched."
        }
        Key::SessionImportUnverified => {
            "Importing from an installed browser is not verified on this system yet. Sign in by hand in a QA profile: the session is saved and reused."
        }
        Key::SessionImportUnsupported => {
            "Importing from an installed browser is not available on this system. Sign in by hand in a QA profile: the session is saved and reused."
        }
        Key::SessionImportPreview => {
            "Preview: importing on this system is not verified yet (NAUTAZ_COOKIE_IMPORT_PREVIEW)."
        }
        Key::SessionOpenQaProfiles => "Open QA profiles",
        Key::SessionAllDomainsShort => "all domains",
        Key::SessionCookiesOne => "{n} cookie",
        Key::SessionCookiesMany => "{n} cookies",
        Key::SessionChipMany => "{n} sessions",
        Key::SimulatedNetwork => "Simulated network",
        Key::SimulatedNetworkTooltip => {
            "An agent intercepts this space's network: {rules} active rules, {hits} requests answered or changed. What you see may not come from the server."
        }
        Key::SessionChipTooltip => "Sessions imported into this space:",
        Key::SessionCustomDir => "Folder",
        Key::SessionImported => "Connected: {n}.",
        Key::SessionErrorKeyring => {
            "Could not read the key from the system keyring. Unlock it and try again."
        }
        Key::SessionErrorSourceNotFound => "That browser or its data folder was not found.",
        Key::SessionErrorProfileNotFound => "That profile was not found.",
        Key::SessionErrorLimit => {
            "This space already has the maximum number of sessions; disconnect one first."
        }
        Key::SessionErrorNoSource => "No default browser: choose one from the list.",
        Key::SessionErrorDb => "Could not read the profile's cookies.",
        Key::SessionErrorUnsupported => "Importing cookies is not available on this platform.",
        Key::SessionErrorLease => {
            "An agent holds this space's lease; the session cannot be changed from the window."
        }
        Key::SessionErrorGeneric => "Could not complete: {n}",
        Key::PrefsCookieDefault => "Default profile (sessions)",
        Key::PrefsCookieAuto => "Automatic",
        Key::PrefsCookieAutoHint => "System browser and its last used profile",
        Key::PrefsCookieEffective => "In use: {n}",
        Key::PrefsCookieOverride => "{n} overrides what you choose here while it is set.",
        Key::PrefsCookieNone => "No supported browser detected.",
        Key::SessionViaAuto => "automatic",
        Key::SessionViaStateFile => "state file",
        Key::SessionViaConfig => "saved in Settings",
        Key::SessionViaExplicit => "chosen in the call",
        Key::SessionSensitiveHeading => {
            "Sensitive sites: not imported unless you tick their category"
        }
        Key::SessionCategoryGoogle => "Google",
        Key::SessionCategoryMicrosoft => "Microsoft",
        Key::SessionCategoryApple => "Apple",
        Key::SessionCategorySocial => "Social networks",
        Key::SessionCategoryEmail => "Email",
        Key::SessionCategoryIdentity => "Identity and passwords",
        Key::SessionCategoryCommerce => "Shopping and payments",
        Key::SessionCategoryBanking => "Banks",
        Key::SessionCategoryWarnGoogle => {
            "Google signs the session out in the source browser once it sees it in Nautaz too."
        }
        Key::SessionCategoryWarnMicrosoft => {
            "Microsoft conditional access can reject the copy or flag the sign-in."
        }
        Key::SessionCategoryWarnApple => {
            "Apple binds the session to the trusted device; it may reject it or raise a sign-in alert."
        }
        Key::SessionCategoryWarnSocial => {
            "Social networks check sessions from another client or IP and may sign out or lock the account."
        }
        Key::SessionCategoryWarnEmail => {
            "The provider may flag the session, and this space will be able to read and send mail."
        }
        Key::SessionCategoryWarnIdentity => {
            "They unlock your other accounts and may be bound to the device."
        }
        Key::SessionCategoryWarnCommerce => {
            "They may flag the copy as fraud, and this space will be able to buy or pay."
        }
        Key::SessionCategoryWarnBanking => {
            "Banks bind the session to the device and may lock the account."
        }
        Key::SessionSkippedSensitive => "Left out as sensitive sites: {n}.",
        Key::SessionSkippedDeviceBound => "Left out as device-bound (Cloudflare): {n}.",
        Key::ArtifactsSection => "Recordings and screenshots",
        Key::ArtifactsScreenshots => "Screenshots",
        Key::ArtifactsRecordings => "Recordings",
        Key::ArtifactsPdf => "PDF",
        Key::ArtifactsEvidence => "Evidence",
        Key::ArtifactsBaselines => "Visual baselines",
        Key::ArtifactsHar => "HAR files",
        Key::ArtifactsTraces => "Traces",
        Key::ArtifactsState => "State files",
        Key::ArtifactsHeap => "Heap snapshots",
        Key::ArtifactsStateNote => "Holds sessions (cookies); never pruned.",
        Key::ArtifactsDataHeading => "Other data",
        Key::ArtifactsViaFlag => "Option {n}",
        Key::ArtifactsViaEnv => "Variable {n}",
        Key::ArtifactsViaConfig => "Saved in settings",
        Key::ArtifactsViaArtifacts => "Under NAUTAZ_ARTIFACTS",
        Key::ArtifactsViaDefault => "Default",
        Key::ArtifactsOverridden => "{n} overrides the saved folder while it is set.",
        Key::ArtifactsPathHint => "Absolute path, e.g. /home/you/Videos",
        Key::ArtifactsApply => "Apply",
        Key::ArtifactsApplyTooltip => "Save this folder; used from now on, no restart",
        Key::ArtifactsOpenFolder => "Open folder",
        Key::ArtifactsOpenTooltip => "Open in the file manager",
        Key::ArtifactsMissingFolder => "Does not exist yet; created with the first file.",
        Key::ArtifactsReset => "Reset",
        Key::ArtifactsResetTooltip => "Forget the saved folder and go back to the default ({n})",
        Key::ArtifactsResetNothing => "No folder is saved",
        Key::ArtifactsLoading => "Reading folders…",
        Key::ArtifactsFormatHeading => "Default recording format",
        Key::ArtifactsFormatBuiltin => "Built-in default · encoded by Nautaz",
        Key::ArtifactsFormatNative => "Encoded by Nautaz",
        Key::ArtifactsFormatFfmpeg => "Uses the system ffmpeg",
        Key::ArtifactsFfmpegChecking => "Checking ffmpeg…",
        Key::ArtifactsFfmpegMissing => "Unavailable: {n}",
        Key::ArtifactsErrorRelative => "Type an absolute path (starting with /).",
        Key::ArtifactsErrorParent => "The path cannot contain “..”.",
        Key::ArtifactsErrorInvalid => "Invalid folder: {n}",
        Key::ArtifactsErrorRefused => "Nautaz does not save in that folder: {n}",
        Key::ArtifactsErrorUnwritable => "Cannot write to that folder: {n}",
        Key::ArtifactsErrorConfig => "Could not save the setting: {n}",
        Key::ArtifactsErrorGeneric => "Could not complete: {n}",
        Key::ArtifactsErrorOpen => "Could not open the folder: {n}",
        Key::UploadsSection => "Attachments",
        Key::UploadsIntro => {
            "Largest files an agent can attach with upload. Files are read from disk when sent; 1 GB = 1024 MB."
        }
        Key::UploadsPerFile => "Per file",
        Key::UploadsTotal => "Total per upload",
        Key::UploadsSizeHint => "e.g. 500 MB or 4 GB",
        Key::UploadsViaConfig => "Saved in settings",
        Key::UploadsViaDefault => "Default",
        Key::UploadsDefault => "Default: {n} per file, {total} in total.",
        Key::UploadsApplyTooltip => {
            "Save these limits; they apply from the next upload, no restart"
        }
        Key::UploadsResetTooltip => "Go back to the defaults ({n})",
        Key::UploadsResetNothing => "The defaults are already in use",
        Key::UploadsOverridden => "{n} overrides the saved value while it is set.",
        Key::UploadsErrorNumber => "Type a size, e.g. 500 MB or 4 GB.",
        Key::UploadsErrorRange => "Type a size between {n} and {max}.",
        Key::UploadsErrorBelowFile => "The total cannot be below the per-file limit.",
        Key::SettingsNavWindow => "Window",
        Key::SettingsNavSessions => "Sessions",
        Key::SettingsNavData => "Data and files",
        Key::SettingsNavAbout => "About Nautaz",
        Key::SettingsSearch => "Search",
        Key::SettingsSearchLabel => "Search settings",
        Key::SettingsNoResults => "No results",
        Key::SettingsFoldersHeading => "Folders",
        Key::SettingsThemeHint => "“System” follows the desktop theme.",
        Key::SettingsLanguageHint => "Language of the Nautaz controls. Pages do not change.",
        Key::SettingsDistributionHint => "How the spaces share the overview.",
        Key::SettingsSidebarHint => "Ctrl+B collapses or expands it at any time.",
        Key::SettingsCookieHint => {
            "Browser and profile the session is imported from when you connect."
        }
        Key::GroupCreate => "Responsive group",
        Key::GroupCreateTooltip => {
            "Opens three spaces (mobile, tablet and desktop) with the saved viewports and groups them."
        }
        Key::GroupCreateNoRoom => "Three more spaces do not fit: close {n} to create the group.",
        Key::GroupCreating => "Creating the group…",
        Key::GroupError => "Could not create the group: {n}",
        Key::GroupLabel => "Group",
        Key::GroupLeader => "Leader",
        Key::GroupLeaderTooltip => {
            "Leading space: when several members move at once, the others follow this one."
        }
        Key::GroupMemberTooltip => "Member of group {n}.",
        Key::GroupScrollOn => "Scroll synced",
        Key::GroupScrollOff => "Scroll independent",
        Key::GroupScrollTooltip => {
            "Scrolling one member scrolls the others, by an anchor element or, without one, proportionally. Top document only."
        }
        Key::GroupNavOn => "URL synced",
        Key::GroupNavOff => "URL independent",
        Key::GroupNavTooltip => {
            "A navigation in one member is repeated in the others (their leases apply). Clicks and typing stay in their space."
        }
        Key::GroupMode => "Mode",
        Key::GroupModeSynced => "Synced",
        Key::GroupModeIndependent => "Independent",
        Key::GroupModeTooltip => {
            "Synced turns scroll and URL sync on; Independent gives each space its own control back."
        }
        Key::GroupDissolve => "Ungroup",
        Key::GroupDissolveTooltip => "Dissolves the group. The spaces stay open.",
        Key::PresetMobile => "Mobile",
        Key::PresetTablet => "Tablet",
        Key::PresetDesktop => "Desktop",
        Key::SettingsNavViewports => "Viewports",
        Key::ViewportsIntro => {
            "Sizes «Responsive group» opens each space with. Saved for this user; agents use them too."
        }
        Key::ViewportsWidth => "Width",
        Key::ViewportsHeight => "Height",
        Key::ViewportsDpr => "DPR",
        Key::ViewportsTouch => "Touch",
        Key::ViewportsSaved => "Saved",
        Key::ViewportsDefault => "Default: {n}",
        Key::ViewportsInvalid => "Width 240–3840, height 200–2160 and DPR between 0.5 and 4.",
        Key::ViewportsApplyTooltip => "Saves these sizes for new groups.",
        Key::ViewportsResetTooltip => "Back to the default sizes of the three viewports.",
        Key::ViewportsResetNothing => "These are already the default sizes.",
        Key::SettingsNavReports => "Reports",
        Key::ReportsBrandsKeyword => "Report brands",
        Key::ReportsLogoKeyword => "Logo and colors",
        Key::ReportsLanguageKeyword => "Report language",
        Key::SettingsNavAgentGlow => "Agent activity",
        Key::GlowIntro => {
            "An animated halo surrounds the page while an agent controls the space. It only shows in this window: never in screenshots, recordings or evidence."
        }
        Key::GlowEnabled => "Show agent activity",
        Key::GlowEnabledHint => {
            "Turns on when an agent acts on the space and fades out when you take control back."
        }
        Key::GlowComponentsHeading => "Components",
        Key::GlowHalo => "Glowing halo",
        Key::GlowIntensity => "Intensity",
        Key::GlowBlur => "Blur radius",
        Key::GlowSpread => "Inward reach",
        Key::GlowDots => "Micro-dot matrix",
        Key::GlowDotSize => "Dot size",
        Key::GlowDotSpacing => "Dot spacing",
        Key::GlowDotOpacity => "Dot opacity",
        Key::GlowDotOpacityOnLight => "Dot opacity on light pages",
        Key::GlowAdaptive => "Contrast follows the page",
        Key::GlowAdaptiveHint => "On light pages the dots and the halo crests use darker colors.",
        Key::GlowLightThreshold => "Light page threshold",
        Key::GlowMotionHeading => "Motion",
        Key::GlowOrganic => "Organic motion",
        Key::GlowOrganicHint => "Off: a single regular wave at constant speed.",
        Key::GlowFlow => "Flow duration",
        Key::GlowBreathing => "Breathing duration",
        Key::GlowFadeIn => "Fade in",
        Key::GlowFadeOut => "Fade out",
        Key::GlowReducedMotion => "Respect the system's reduced motion",
        Key::GlowReducedActive => {
            "The system asks for reduced motion: the halo stays still and only fades in and out."
        }
        Key::GlowColorsHeading => "Colors",
        Key::GlowColorPrimary => "Primary",
        Key::GlowColorSecondary => "Luminous",
        Key::GlowColorAmbient => "Ambient",
        Key::GlowColorDots => "Micro-dots",
        Key::GlowColorHighlight => "Highlight",
        Key::GlowColorDotsOnLight => "Dots on light pages",
        Key::GlowColorInvalid => "Enter a #RRGGBB color",
        Key::GlowReset => "Reset to defaults",
        Key::GlowFileHint => {
            "Also editable in {n}, object agent_activity_glow: changes apply when the file is saved."
        }
        Key::GlowUnavailable => "Unavailable on this device: {n}",
    }
}

/// Spec 044-A: strings of the «Informes» / «Reports» settings section (report brands).
/// Same rule as [`Key`]: an exhaustive `match` per locale, so a missing translation does
/// not compile. Kept apart from `Key` so the section's many strings stay in one block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BrandKey {
    NewBrandName,
    CopySuffix,
    ErrNameRequired,
    ErrTooLong,
    ErrIdFormat,
    ErrIdTaken,
    ErrPartyName,
    ErrLogoPath,
    ErrHex,
    ErrNotFound,
    ErrReadOnly,
    ErrLimit,
    ErrLogoNotFound,
    ErrLogoInvalid,
    ErrPathNotAllowed,
    ErrStoreInvalid,
    ErrInvalid,
    ErrOther,
    ColorPrimary,
    ColorAccent,
    ColorText,
    ColorTextMuted,
    ColorBackground,
    ColorSurface,
    ColorBorder,
    ColorOnPrimary,
    ColorDanger,
    ColorWarning,
    ColorInfo,
    ColorPass,
    PairOn,
    Intro,
    ListHeading,
    Add,
    AddTooltip,
    Duplicate,
    DuplicateTooltip,
    Delete,
    DeleteTooltip,
    MakeDefault,
    MakeDefaultTooltip,
    UseNautaz,
    UseNautazTooltip,
    LimitReached,
    NothingSelected,
    DefaultChip,
    ReadOnly,
    BuiltinNote,
    EmptyTitle,
    EmptyBody,
    Loading,
    LoadError,
    RowWarnings,
    RowError,
    EditorNew,
    Unsaved,
    SavedState,
    Save,
    SaveTooltip,
    SaveNothing,
    SaveInvalid,
    Discard,
    DiscardTooltip,
    ResetField,
    ResetFieldTooltip,
    Working,
    FieldName,
    FieldId,
    FieldIdHint,
    IssuerHeading,
    IssuerHint,
    RecipientHeading,
    RecipientHint,
    PartyName,
    PartyUrl,
    PartyUrlHint,
    PartyLogo,
    LogoHint,
    LogoRemove,
    LogoStored,
    LogoNoPreview,
    LogoUnreadable,
    Browse,
    BrowseTooltip,
    BrowseOpen,
    BrowseChecking,
    BrowseUnavailable,
    BrowseNotLocal,
    BrowseNotUtf8,
    BrowseFailed,
    BrowseTitleIssuer,
    BrowseTitleRecipient,
    BrowseAccept,
    BrowseFilterImages,
    BrowseFilterAll,
    FieldFooter,
    FooterHint,
    FieldLocale,
    LocaleEn,
    LocaleEs,
    ColorsHeading,
    ColorsHint,
    ColorCustom,
    ColorDefault,
    SwatchTooltip,
    Eyedropper,
    EyedropperStatus,
    EyedropperCancel,
    EyedropperNoSpace,
    EyedropperMissed,
    Picked,
    PickerHue,
    PickerSv,
    PickerHex,
    PickerCurrent,
    ContrastHeading,
    ContrastHint,
    ContrastPass,
    ContrastFail,
    ContrastPending,
    AdjustedAs,
    AdjustedNote,
    PreviewHeading,
    PreviewTitle,
    PreviewFor,
    PreviewCredit,
    PreviewError,
    DeleteTitle,
    DeleteBody,
    DeleteConfirm,
    Cancel,
    DeletedNote,
    SavedNote,
}

impl BrandKey {
    pub const ALL: [BrandKey; 133] = [
        BrandKey::NewBrandName,
        BrandKey::CopySuffix,
        BrandKey::ErrNameRequired,
        BrandKey::ErrTooLong,
        BrandKey::ErrIdFormat,
        BrandKey::ErrIdTaken,
        BrandKey::ErrPartyName,
        BrandKey::ErrLogoPath,
        BrandKey::ErrHex,
        BrandKey::ErrNotFound,
        BrandKey::ErrReadOnly,
        BrandKey::ErrLimit,
        BrandKey::ErrLogoNotFound,
        BrandKey::ErrLogoInvalid,
        BrandKey::ErrPathNotAllowed,
        BrandKey::ErrStoreInvalid,
        BrandKey::ErrInvalid,
        BrandKey::ErrOther,
        BrandKey::ColorPrimary,
        BrandKey::ColorAccent,
        BrandKey::ColorText,
        BrandKey::ColorTextMuted,
        BrandKey::ColorBackground,
        BrandKey::ColorSurface,
        BrandKey::ColorBorder,
        BrandKey::ColorOnPrimary,
        BrandKey::ColorDanger,
        BrandKey::ColorWarning,
        BrandKey::ColorInfo,
        BrandKey::ColorPass,
        BrandKey::PairOn,
        BrandKey::Intro,
        BrandKey::ListHeading,
        BrandKey::Add,
        BrandKey::AddTooltip,
        BrandKey::Duplicate,
        BrandKey::DuplicateTooltip,
        BrandKey::Delete,
        BrandKey::DeleteTooltip,
        BrandKey::MakeDefault,
        BrandKey::MakeDefaultTooltip,
        BrandKey::UseNautaz,
        BrandKey::UseNautazTooltip,
        BrandKey::LimitReached,
        BrandKey::NothingSelected,
        BrandKey::DefaultChip,
        BrandKey::ReadOnly,
        BrandKey::BuiltinNote,
        BrandKey::EmptyTitle,
        BrandKey::EmptyBody,
        BrandKey::Loading,
        BrandKey::LoadError,
        BrandKey::RowWarnings,
        BrandKey::RowError,
        BrandKey::EditorNew,
        BrandKey::Unsaved,
        BrandKey::SavedState,
        BrandKey::Save,
        BrandKey::SaveTooltip,
        BrandKey::SaveNothing,
        BrandKey::SaveInvalid,
        BrandKey::Discard,
        BrandKey::DiscardTooltip,
        BrandKey::ResetField,
        BrandKey::ResetFieldTooltip,
        BrandKey::Working,
        BrandKey::FieldName,
        BrandKey::FieldId,
        BrandKey::FieldIdHint,
        BrandKey::IssuerHeading,
        BrandKey::IssuerHint,
        BrandKey::RecipientHeading,
        BrandKey::RecipientHint,
        BrandKey::PartyName,
        BrandKey::PartyUrl,
        BrandKey::PartyUrlHint,
        BrandKey::PartyLogo,
        BrandKey::LogoHint,
        BrandKey::LogoRemove,
        BrandKey::LogoStored,
        BrandKey::LogoNoPreview,
        BrandKey::LogoUnreadable,
        BrandKey::Browse,
        BrandKey::BrowseTooltip,
        BrandKey::BrowseOpen,
        BrandKey::BrowseChecking,
        BrandKey::BrowseUnavailable,
        BrandKey::BrowseNotLocal,
        BrandKey::BrowseNotUtf8,
        BrandKey::BrowseFailed,
        BrandKey::BrowseTitleIssuer,
        BrandKey::BrowseTitleRecipient,
        BrandKey::BrowseAccept,
        BrandKey::BrowseFilterImages,
        BrandKey::BrowseFilterAll,
        BrandKey::FieldFooter,
        BrandKey::FooterHint,
        BrandKey::FieldLocale,
        BrandKey::LocaleEn,
        BrandKey::LocaleEs,
        BrandKey::ColorsHeading,
        BrandKey::ColorsHint,
        BrandKey::ColorCustom,
        BrandKey::ColorDefault,
        BrandKey::SwatchTooltip,
        BrandKey::Eyedropper,
        BrandKey::EyedropperStatus,
        BrandKey::EyedropperCancel,
        BrandKey::EyedropperNoSpace,
        BrandKey::EyedropperMissed,
        BrandKey::Picked,
        BrandKey::PickerHue,
        BrandKey::PickerSv,
        BrandKey::PickerHex,
        BrandKey::PickerCurrent,
        BrandKey::ContrastHeading,
        BrandKey::ContrastHint,
        BrandKey::ContrastPass,
        BrandKey::ContrastFail,
        BrandKey::ContrastPending,
        BrandKey::AdjustedAs,
        BrandKey::AdjustedNote,
        BrandKey::PreviewHeading,
        BrandKey::PreviewTitle,
        BrandKey::PreviewFor,
        BrandKey::PreviewCredit,
        BrandKey::PreviewError,
        BrandKey::DeleteTitle,
        BrandKey::DeleteBody,
        BrandKey::DeleteConfirm,
        BrandKey::Cancel,
        BrandKey::DeletedNote,
        BrandKey::SavedNote,
    ];
}

pub fn tr_brand(locale: Locale, key: BrandKey) -> &'static str {
    match locale {
        Locale::Es => brand_es(key),
        Locale::En => brand_en(key),
    }
}

/// [`tr_brand`] with `{n}` substituted.
pub fn tr_brand_n(locale: Locale, key: BrandKey, n: impl std::fmt::Display) -> String {
    tr_brand(locale, key).replace("{n}", &n.to_string())
}

fn brand_es(key: BrandKey) -> &'static str {
    match key {
        BrandKey::NewBrandName => "Marca nueva",
        BrandKey::CopySuffix => "(copia)",
        BrandKey::ErrNameRequired => "Escribe un nombre para la marca.",
        BrandKey::ErrTooLong => "Demasiado largo (máximo 200 caracteres; 300 en la web).",
        BrandKey::ErrIdFormat => "Usa de 1 a 40 letras minúsculas, cifras o guiones (a-z, 0-9, -).",
        BrandKey::ErrIdTaken => "Ese id ya existe. Elige otro.",
        BrandKey::ErrPartyName => "Falta el nombre: es obligatorio si hay web o logotipo.",
        BrandKey::ErrLogoPath => "Escribe una ruta absoluta (empieza por /) sin «..».",
        BrandKey::ErrHex => "Escribe el color como #RRGGBB (por ejemplo #236F7A).",
        BrandKey::ErrNotFound => "Esa marca ya no existe. Actualiza la lista.",
        BrandKey::ErrReadOnly => {
            "La marca Nautaz es de solo lectura. Duplícala para crear una propia."
        }
        BrandKey::ErrLimit => {
            "Ya hay {n} marcas guardadas, el máximo. Elimina una para añadir otra."
        }
        BrandKey::ErrLogoNotFound => "No se encontró el archivo del logotipo. Revisa la ruta.",
        BrandKey::ErrLogoInvalid => {
            "El logotipo debe ser un PNG, JPEG, WebP o SVG de hasta 512 KB."
        }
        BrandKey::ErrPathNotAllowed => {
            "Esa ruta no está permitida. Usa un archivo normal, sin enlaces."
        }
        BrandKey::ErrStoreInvalid => {
            "El archivo de marcas está dañado. Revísalo o bórralo para empezar de cero."
        }
        BrandKey::ErrInvalid => "Valor no válido: {n}",
        BrandKey::ErrOther => "No se pudo aplicar el cambio ({n}).",
        BrandKey::ColorPrimary => "Primario",
        BrandKey::ColorAccent => "Acento",
        BrandKey::ColorText => "Texto",
        BrandKey::ColorTextMuted => "Texto secundario",
        BrandKey::ColorBackground => "Fondo",
        BrandKey::ColorSurface => "Superficie",
        BrandKey::ColorBorder => "Borde",
        BrandKey::ColorOnPrimary => "Texto sobre el primario",
        BrandKey::ColorDanger => "Error",
        BrandKey::ColorWarning => "Aviso",
        BrandKey::ColorInfo => "Información",
        BrandKey::ColorPass => "Correcto",
        BrandKey::PairOn => "{fg} sobre {bg}",
        BrandKey::Intro => {
            "La marca que llevan los informes que exportas: nombres, logotipos, colores y pie. La marca por defecto se usa cuando no eliges otra al exportar."
        }
        BrandKey::ListHeading => "Marcas",
        BrandKey::Add => "Añadir marca",
        BrandKey::AddTooltip => "Crea una marca nueva con los colores de Nautaz.",
        BrandKey::Duplicate => "Duplicar",
        BrandKey::DuplicateTooltip => "Crea una copia de la marca seleccionada.",
        BrandKey::Delete => "Eliminar",
        BrandKey::DeleteTooltip => "Elimina la marca seleccionada (pide confirmación).",
        BrandKey::MakeDefault => "Usar por defecto",
        BrandKey::MakeDefaultTooltip => "Los informes usarán esta marca cuando no elijas otra.",
        BrandKey::UseNautaz => "Volver a Nautaz",
        BrandKey::UseNautazTooltip => "Los informes vuelven a usar la marca Nautaz por defecto.",
        BrandKey::LimitReached => "Máximo {n} marcas: elimina una para añadir otra.",
        BrandKey::NothingSelected => "Selecciona una marca de la lista.",
        BrandKey::DefaultChip => "Por defecto",
        BrandKey::ReadOnly => "Solo lectura",
        BrandKey::BuiltinNote => {
            "La marca Nautaz viene integrada y no se puede cambiar. Duplícala para crear una propia con tus colores."
        }
        BrandKey::EmptyTitle => "Aún no tienes marcas propias.",
        BrandKey::EmptyBody => {
            "Crea una con el nombre, el logotipo y los colores de tu equipo o de tu cliente."
        }
        BrandKey::Loading => "Cargando marcas…",
        BrandKey::LoadError => "No se pudieron leer las marcas: {n}",
        BrandKey::RowWarnings => "Colores ajustados: {n}",
        BrandKey::RowError => "No se puede usar: {n}",
        BrandKey::EditorNew => "Marca nueva (sin guardar)",
        BrandKey::Unsaved => "Cambios sin guardar",
        BrandKey::SavedState => "Guardada",
        BrandKey::Save => "Guardar",
        BrandKey::SaveTooltip => "Guarda la marca para los próximos informes.",
        BrandKey::SaveNothing => "No hay cambios que guardar.",
        BrandKey::SaveInvalid => "Corrige los campos marcados para guardar.",
        BrandKey::Discard => "Descartar",
        BrandKey::DiscardTooltip => "Deshace los cambios sin guardar.",
        BrandKey::ResetField => "Restablecer",
        BrandKey::ResetFieldTooltip => "Vuelve al valor de Nautaz para este campo.",
        BrandKey::Working => "Aplicando…",
        BrandKey::FieldName => "Nombre visible",
        BrandKey::FieldId => "Id",
        BrandKey::FieldIdHint => {
            "Se usa al exportar: brand «{n}». Solo se elige al crear la marca."
        }
        BrandKey::IssuerHeading => "Emisor",
        BrandKey::IssuerHint => "Quien firma el informe (tu equipo o empresa).",
        BrandKey::RecipientHeading => "Destinatario (opcional)",
        BrandKey::RecipientHint => "Para quién es el informe. Déjalo vacío si no aplica.",
        BrandKey::PartyName => "Nombre",
        BrandKey::PartyUrl => "Web",
        BrandKey::PartyUrlHint => "Se muestra como texto, nunca como enlace activo.",
        BrandKey::PartyLogo => "Logotipo",
        BrandKey::LogoHint => {
            "Ruta absoluta a un PNG, JPEG, WebP o SVG de hasta 512 KB. Se guarda una copia."
        }
        BrandKey::LogoRemove => "Quitar logotipo",
        BrandKey::LogoStored => "Guardado · {n}",
        BrandKey::LogoNoPreview => "Sin vista previa en la ventana ({n})",
        BrandKey::LogoUnreadable => "No se puede leer el archivo.",
        BrandKey::Browse => "Buscar…",
        BrandKey::BrowseTooltip => "Elegir la imagen con el selector de archivos del sistema",
        BrandKey::BrowseOpen => "El selector de archivos está abierto; elige la imagen o ciérralo.",
        BrandKey::BrowseChecking => "Comprobando el selector de archivos del sistema…",
        BrandKey::BrowseUnavailable => "No hay selector de archivos del sistema; escribe la ruta.",
        BrandKey::BrowseNotLocal => {
            "Ese archivo no está en este equipo ({n}). Elige un archivo local."
        }
        BrandKey::BrowseNotUtf8 => {
            "El nombre del archivo no es texto válido; renómbralo o escribe la ruta."
        }
        BrandKey::BrowseFailed => "No se pudo usar el selector de archivos ({n}); escribe la ruta.",
        BrandKey::BrowseTitleIssuer => "Elegir el logotipo del emisor",
        BrandKey::BrowseTitleRecipient => "Elegir el logotipo del destinatario",
        BrandKey::BrowseAccept => "Elegir",
        BrandKey::BrowseFilterImages => "Imágenes (PNG, JPEG, WebP, SVG)",
        BrandKey::BrowseFilterAll => "Todos los archivos",
        BrandKey::FieldFooter => "Pie de página",
        BrandKey::FooterHint => "Texto breve al final del informe, por ejemplo «Confidencial».",
        BrandKey::FieldLocale => "Idioma del informe",
        BrandKey::LocaleEn => "Inglés (por defecto)",
        BrandKey::LocaleEs => "Español",
        BrandKey::ColorsHeading => "Colores",
        BrandKey::ColorsHint => {
            "Sin color propio se usa el de Nautaz. Los colores son opacos (sin transparencia) para poder garantizar el contraste."
        }
        BrandKey::ColorCustom => "Color personalizado",
        BrandKey::ColorDefault => "Color de Nautaz",
        BrandKey::SwatchTooltip => "Elegir color",
        BrandKey::Eyedropper => "Tomar color de un espacio",
        BrandKey::EyedropperStatus => {
            "Haz clic en un espacio para tomar su color para «{n}». Esc cancela."
        }
        BrandKey::EyedropperCancel => "Cancelar",
        BrandKey::EyedropperNoSpace => "No hay espacios abiertos de los que tomar un color.",
        BrandKey::EyedropperMissed => {
            "Ese punto no es parte de una página. Haz clic dentro de la página."
        }
        BrandKey::Picked => "Color tomado: {n}",
        BrandKey::PickerHue => "Tono",
        BrandKey::PickerSv => "Saturación y brillo",
        BrandKey::PickerHex => "Hex",
        BrandKey::PickerCurrent => "Color actual",
        BrandKey::ContrastHeading => "Contraste (WCAG)",
        BrandKey::ContrastHint => {
            "Cada pareja de texto debe llegar a 4,5:1. Si no llega, el informe usa el tono más cercano que cumple."
        }
        BrandKey::ContrastPass => "Cumple",
        BrandKey::ContrastFail => "No cumple",
        BrandKey::ContrastPending => "Comprobando…",
        BrandKey::AdjustedAs => "Se verá como {n}",
        BrandKey::AdjustedNote => {
            "No llega al contraste mínimo ({n}); el informe usa el tono más cercano que cumple."
        }
        BrandKey::PreviewHeading => "Vista previa",
        BrandKey::PreviewTitle => "Informe de QA",
        BrandKey::PreviewFor => "Para {n}",
        BrandKey::PreviewCredit => "Generado con Nautaz Browser",
        BrandKey::PreviewError => "No se pudo comprobar: {n}",
        BrandKey::DeleteTitle => "¿Eliminar la marca «{n}»?",
        BrandKey::DeleteBody => {
            "Los informes ya exportados no cambian. Si era la marca por defecto, los próximos usarán Nautaz."
        }
        BrandKey::DeleteConfirm => "Eliminar marca",
        BrandKey::Cancel => "Cancelar",
        BrandKey::DeletedNote => "Marca «{n}» eliminada.",
        BrandKey::SavedNote => "Marca «{n}» guardada.",
    }
}

fn brand_en(key: BrandKey) -> &'static str {
    match key {
        BrandKey::NewBrandName => "New brand",
        BrandKey::CopySuffix => "(copy)",
        BrandKey::ErrNameRequired => "Enter a name for the brand.",
        BrandKey::ErrTooLong => "Too long (200 characters at most; 300 for the website).",
        BrandKey::ErrIdFormat => "Use 1 to 40 lowercase letters, digits or hyphens (a-z, 0-9, -).",
        BrandKey::ErrIdTaken => "That id is already used. Choose another.",
        BrandKey::ErrPartyName => "Name missing: it is required when there is a website or logo.",
        BrandKey::ErrLogoPath => "Enter an absolute path (starting with /) without \"..\".",
        BrandKey::ErrHex => "Write the color as #RRGGBB (for example #236F7A).",
        BrandKey::ErrNotFound => "That brand no longer exists. Refresh the list.",
        BrandKey::ErrReadOnly => "The Nautaz brand is read-only. Duplicate it to make your own.",
        BrandKey::ErrLimit => {
            "There are already {n} saved brands, the maximum. Delete one to add another."
        }
        BrandKey::ErrLogoNotFound => "The logo file was not found. Check the path.",
        BrandKey::ErrLogoInvalid => "The logo must be a PNG, JPEG, WebP or SVG of up to 512 KB.",
        BrandKey::ErrPathNotAllowed => "That path is not allowed. Use a regular file, not a link.",
        BrandKey::ErrStoreInvalid => {
            "The brands file is damaged. Check it or delete it to start over."
        }
        BrandKey::ErrInvalid => "Invalid value: {n}",
        BrandKey::ErrOther => "Could not apply the change ({n}).",
        BrandKey::ColorPrimary => "Primary",
        BrandKey::ColorAccent => "Accent",
        BrandKey::ColorText => "Text",
        BrandKey::ColorTextMuted => "Secondary text",
        BrandKey::ColorBackground => "Background",
        BrandKey::ColorSurface => "Surface",
        BrandKey::ColorBorder => "Border",
        BrandKey::ColorOnPrimary => "Text on primary",
        BrandKey::ColorDanger => "Error",
        BrandKey::ColorWarning => "Warning",
        BrandKey::ColorInfo => "Info",
        BrandKey::ColorPass => "Pass",
        BrandKey::PairOn => "{fg} on {bg}",
        BrandKey::Intro => {
            "The brand your exported reports carry: names, logos, colors and footer. The default brand is used when you do not choose another one on export."
        }
        BrandKey::ListHeading => "Brands",
        BrandKey::Add => "Add brand",
        BrandKey::AddTooltip => "Creates a new brand with the Nautaz colors.",
        BrandKey::Duplicate => "Duplicate",
        BrandKey::DuplicateTooltip => "Creates a copy of the selected brand.",
        BrandKey::Delete => "Delete",
        BrandKey::DeleteTooltip => "Deletes the selected brand (asks first).",
        BrandKey::MakeDefault => "Use as default",
        BrandKey::MakeDefaultTooltip => "Reports use this brand when you do not choose another.",
        BrandKey::UseNautaz => "Back to Nautaz",
        BrandKey::UseNautazTooltip => "Reports go back to the Nautaz brand by default.",
        BrandKey::LimitReached => "At most {n} brands: delete one to add another.",
        BrandKey::NothingSelected => "Select a brand in the list.",
        BrandKey::DefaultChip => "Default",
        BrandKey::ReadOnly => "Read-only",
        BrandKey::BuiltinNote => {
            "The Nautaz brand is built in and cannot be changed. Duplicate it to make your own with your colors."
        }
        BrandKey::EmptyTitle => "You have no brands of your own yet.",
        BrandKey::EmptyBody => {
            "Create one with the name, logo and colors of your team or your client."
        }
        BrandKey::Loading => "Loading brands…",
        BrandKey::LoadError => "Could not read the brands: {n}",
        BrandKey::RowWarnings => "Adjusted colors: {n}",
        BrandKey::RowError => "Cannot be used: {n}",
        BrandKey::EditorNew => "New brand (not saved)",
        BrandKey::Unsaved => "Unsaved changes",
        BrandKey::SavedState => "Saved",
        BrandKey::Save => "Save",
        BrandKey::SaveTooltip => "Saves the brand for the next reports.",
        BrandKey::SaveNothing => "There are no changes to save.",
        BrandKey::SaveInvalid => "Fix the marked fields to save.",
        BrandKey::Discard => "Discard",
        BrandKey::DiscardTooltip => "Undoes the unsaved changes.",
        BrandKey::ResetField => "Reset",
        BrandKey::ResetFieldTooltip => "Goes back to the Nautaz value for this field.",
        BrandKey::Working => "Applying…",
        BrandKey::FieldName => "Display name",
        BrandKey::FieldId => "Id",
        BrandKey::FieldIdHint => {
            "Used on export: brand \"{n}\". Chosen only when the brand is created."
        }
        BrandKey::IssuerHeading => "Issuer",
        BrandKey::IssuerHint => "Who signs the report (your team or company).",
        BrandKey::RecipientHeading => "Recipient (optional)",
        BrandKey::RecipientHint => "Who the report is for. Leave it empty if it does not apply.",
        BrandKey::PartyName => "Name",
        BrandKey::PartyUrl => "Website",
        BrandKey::PartyUrlHint => "Shown as text, never as an active link.",
        BrandKey::PartyLogo => "Logo",
        BrandKey::LogoHint => {
            "Absolute path to a PNG, JPEG, WebP or SVG of up to 512 KB. A copy is stored."
        }
        BrandKey::LogoRemove => "Remove logo",
        BrandKey::LogoStored => "Stored · {n}",
        BrandKey::LogoNoPreview => "No preview in the window ({n})",
        BrandKey::LogoUnreadable => "The file cannot be read.",
        BrandKey::Browse => "Browse…",
        BrandKey::BrowseTooltip => "Choose the image with the system file chooser",
        BrandKey::BrowseOpen => "The file chooser is open; pick the image or close it.",
        BrandKey::BrowseChecking => "Checking for the system file chooser…",
        BrandKey::BrowseUnavailable => "No system file chooser; type the path.",
        BrandKey::BrowseNotLocal => "That file is not on this computer ({n}). Choose a local file.",
        BrandKey::BrowseNotUtf8 => "The file name is not valid text; rename it or type the path.",
        BrandKey::BrowseFailed => "The file chooser could not be used ({n}); type the path.",
        BrandKey::BrowseTitleIssuer => "Choose the issuer logo",
        BrandKey::BrowseTitleRecipient => "Choose the recipient logo",
        BrandKey::BrowseAccept => "Choose",
        BrandKey::BrowseFilterImages => "Images (PNG, JPEG, WebP, SVG)",
        BrandKey::BrowseFilterAll => "All files",
        BrandKey::FieldFooter => "Footer",
        BrandKey::FooterHint => {
            "Short text at the end of the report, for example \"Confidential\"."
        }
        BrandKey::FieldLocale => "Report language",
        BrandKey::LocaleEn => "English (default)",
        BrandKey::LocaleEs => "Spanish",
        BrandKey::ColorsHeading => "Colors",
        BrandKey::ColorsHint => {
            "Without a color of its own, the Nautaz color is used. Colors are opaque (no transparency) so contrast can be guaranteed."
        }
        BrandKey::ColorCustom => "Custom color",
        BrandKey::ColorDefault => "Nautaz color",
        BrandKey::SwatchTooltip => "Choose a color",
        BrandKey::Eyedropper => "Pick a color from a space",
        BrandKey::EyedropperStatus => "Click a space to take its color for \"{n}\". Esc cancels.",
        BrandKey::EyedropperCancel => "Cancel",
        BrandKey::EyedropperNoSpace => "There are no open spaces to take a color from.",
        BrandKey::EyedropperMissed => "That point is not part of a page. Click inside the page.",
        BrandKey::Picked => "Color taken: {n}",
        BrandKey::PickerHue => "Hue",
        BrandKey::PickerSv => "Saturation and brightness",
        BrandKey::PickerHex => "Hex",
        BrandKey::PickerCurrent => "Current color",
        BrandKey::ContrastHeading => "Contrast (WCAG)",
        BrandKey::ContrastHint => {
            "Every text pair must reach 4.5:1. If it does not, the report uses the nearest shade that does."
        }
        BrandKey::ContrastPass => "Passes",
        BrandKey::ContrastFail => "Fails",
        BrandKey::ContrastPending => "Checking…",
        BrandKey::AdjustedAs => "Will look like {n}",
        BrandKey::AdjustedNote => {
            "Below the minimum contrast ({n}); the report uses the nearest shade that passes."
        }
        BrandKey::PreviewHeading => "Preview",
        BrandKey::PreviewTitle => "QA report",
        BrandKey::PreviewFor => "For {n}",
        BrandKey::PreviewCredit => "Generated with Nautaz Browser",
        BrandKey::PreviewError => "Could not check: {n}",
        BrandKey::DeleteTitle => "Delete the brand \"{n}\"?",
        BrandKey::DeleteBody => {
            "Reports already exported do not change. If it was the default brand, the next ones use Nautaz."
        }
        BrandKey::DeleteConfirm => "Delete brand",
        BrandKey::Cancel => "Cancel",
        BrandKey::DeletedNote => "Brand \"{n}\" deleted.",
        BrandKey::SavedNote => "Brand \"{n}\" saved.",
    }
}

/// Spec 042-A: strings of the «Conectar mi agente» / «Connect my agent» assistant and of
/// its summary in «Agentes». Same rule as [`Key`]: an exhaustive `match` per locale, so a
/// missing translation does not compile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectKey {
    Title,
    StepOf,
    StepChoose,
    StepConfigure,
    StepVerify,
    Back,
    Next,
    Done,
    Close,
    CloseNote,
    ChooseIntro,
    GenericName,
    GenericHint,
    DetectChecking,
    DetectCli,
    DetectCliVersion,
    DetectConfig,
    DetectManual,
    DetectNone,
    DetectNoneHint,
    Selected,
    ConfigureIntro,
    ScopeLabel,
    ScopeUser,
    ScopeProject,
    ProjectLabel,
    ProjectBrowse,
    ProjectUse,
    ProjectChooserTitle,
    ProjectChooserAccept,
    ProjectHint,
    ChooserUnavailable,
    ChooserFailed,
    ChooserNotLocal,
    PreviewHeading,
    PreviewLoading,
    TargetFile,
    TargetCli,
    TargetCliNoFile,
    TargetManual,
    OtherServers,
    ForeignHidden,
    ManualHeading,
    StateAbsent,
    StateOutdated,
    StateConfigured,
    StateForeign,
    StateManual,
    Apply,
    Applying,
    Copy,
    Copied,
    Revert,
    Reverting,
    ApplyDisabledUnchanged,
    ApplyDisabledConflict,
    ApplyDisabledError,
    RevertDisabled,
    ResultCreate,
    ResultUpdate,
    ResultUnchanged,
    ResultRemove,
    ResultNothing,
    ErrConflict,
    ErrConflictAction,
    ErrInvalid,
    ErrInvalidAction,
    ErrChanged,
    ErrChangedAction,
    ErrRevertConflict,
    ErrRevertConflictAction,
    ErrCliMissing,
    ErrCliMissingAction,
    ErrCliFailed,
    ErrCliFailedAction,
    ErrScope,
    ErrScopeAction,
    ErrProject,
    ErrProjectAction,
    ErrWrite,
    ErrWriteAction,
    ErrExecutable,
    ErrExecutableAction,
    ErrEndpoint,
    ErrEndpointAction,
    ErrMcp,
    ErrMcpAction,
    ErrMcpTools,
    ErrMcpToolsAction,
    ErrIsolated,
    ErrIsolatedAction,
    ErrUnavailable,
    ErrUnavailableAction,
    ErrOther,
    ErrOtherAction,
    VerifyIntro,
    RunChecks,
    RunAgain,
    StageExecutable,
    StageEndpoint,
    StageMcp,
    StageIsolated,
    StageWaiting,
    StageRunning,
    StagePass,
    StageFail,
    StageSkip,
    DetailTools,
    DetailMarker,
    DetailMarkerClosed,
    DetailEndpointEnv,
    SkipNoBrowser,
    SkipEndpoint,
    SkipEarlier,
    LevelsHeading,
    LevelConfigured,
    LevelServer,
    LevelAgent,
    LevelYes,
    LevelNo,
    LevelNotChecked,
    LevelWaiting,
    LevelNa,
    AgentHint,
    AgentSeen,
    Recheck,
    GenericAgentNote,
    AgentsConnectHint,
    SummaryHeading,
    SummaryChecking,
    EmptyConnectHint,
}

impl ConnectKey {
    pub const ALL: [ConnectKey; 131] = [
        ConnectKey::Title,
        ConnectKey::StepOf,
        ConnectKey::StepChoose,
        ConnectKey::StepConfigure,
        ConnectKey::StepVerify,
        ConnectKey::Back,
        ConnectKey::Next,
        ConnectKey::Done,
        ConnectKey::Close,
        ConnectKey::CloseNote,
        ConnectKey::ChooseIntro,
        ConnectKey::GenericName,
        ConnectKey::GenericHint,
        ConnectKey::DetectChecking,
        ConnectKey::DetectCli,
        ConnectKey::DetectCliVersion,
        ConnectKey::DetectConfig,
        ConnectKey::DetectManual,
        ConnectKey::DetectNone,
        ConnectKey::DetectNoneHint,
        ConnectKey::Selected,
        ConnectKey::ConfigureIntro,
        ConnectKey::ScopeLabel,
        ConnectKey::ScopeUser,
        ConnectKey::ScopeProject,
        ConnectKey::ProjectLabel,
        ConnectKey::ProjectBrowse,
        ConnectKey::ProjectUse,
        ConnectKey::ProjectChooserTitle,
        ConnectKey::ProjectChooserAccept,
        ConnectKey::ProjectHint,
        ConnectKey::ChooserUnavailable,
        ConnectKey::ChooserFailed,
        ConnectKey::ChooserNotLocal,
        ConnectKey::PreviewHeading,
        ConnectKey::PreviewLoading,
        ConnectKey::TargetFile,
        ConnectKey::TargetCli,
        ConnectKey::TargetCliNoFile,
        ConnectKey::TargetManual,
        ConnectKey::OtherServers,
        ConnectKey::ForeignHidden,
        ConnectKey::ManualHeading,
        ConnectKey::StateAbsent,
        ConnectKey::StateOutdated,
        ConnectKey::StateConfigured,
        ConnectKey::StateForeign,
        ConnectKey::StateManual,
        ConnectKey::Apply,
        ConnectKey::Applying,
        ConnectKey::Copy,
        ConnectKey::Copied,
        ConnectKey::Revert,
        ConnectKey::Reverting,
        ConnectKey::ApplyDisabledUnchanged,
        ConnectKey::ApplyDisabledConflict,
        ConnectKey::ApplyDisabledError,
        ConnectKey::RevertDisabled,
        ConnectKey::ResultCreate,
        ConnectKey::ResultUpdate,
        ConnectKey::ResultUnchanged,
        ConnectKey::ResultRemove,
        ConnectKey::ResultNothing,
        ConnectKey::ErrConflict,
        ConnectKey::ErrConflictAction,
        ConnectKey::ErrInvalid,
        ConnectKey::ErrInvalidAction,
        ConnectKey::ErrChanged,
        ConnectKey::ErrChangedAction,
        ConnectKey::ErrRevertConflict,
        ConnectKey::ErrRevertConflictAction,
        ConnectKey::ErrCliMissing,
        ConnectKey::ErrCliMissingAction,
        ConnectKey::ErrCliFailed,
        ConnectKey::ErrCliFailedAction,
        ConnectKey::ErrScope,
        ConnectKey::ErrScopeAction,
        ConnectKey::ErrProject,
        ConnectKey::ErrProjectAction,
        ConnectKey::ErrWrite,
        ConnectKey::ErrWriteAction,
        ConnectKey::ErrExecutable,
        ConnectKey::ErrExecutableAction,
        ConnectKey::ErrEndpoint,
        ConnectKey::ErrEndpointAction,
        ConnectKey::ErrMcp,
        ConnectKey::ErrMcpAction,
        ConnectKey::ErrMcpTools,
        ConnectKey::ErrMcpToolsAction,
        ConnectKey::ErrIsolated,
        ConnectKey::ErrIsolatedAction,
        ConnectKey::ErrUnavailable,
        ConnectKey::ErrUnavailableAction,
        ConnectKey::ErrOther,
        ConnectKey::ErrOtherAction,
        ConnectKey::VerifyIntro,
        ConnectKey::RunChecks,
        ConnectKey::RunAgain,
        ConnectKey::StageExecutable,
        ConnectKey::StageEndpoint,
        ConnectKey::StageMcp,
        ConnectKey::StageIsolated,
        ConnectKey::StageWaiting,
        ConnectKey::StageRunning,
        ConnectKey::StagePass,
        ConnectKey::StageFail,
        ConnectKey::StageSkip,
        ConnectKey::DetailTools,
        ConnectKey::DetailMarker,
        ConnectKey::DetailMarkerClosed,
        ConnectKey::DetailEndpointEnv,
        ConnectKey::SkipNoBrowser,
        ConnectKey::SkipEndpoint,
        ConnectKey::SkipEarlier,
        ConnectKey::LevelsHeading,
        ConnectKey::LevelConfigured,
        ConnectKey::LevelServer,
        ConnectKey::LevelAgent,
        ConnectKey::LevelYes,
        ConnectKey::LevelNo,
        ConnectKey::LevelNotChecked,
        ConnectKey::LevelWaiting,
        ConnectKey::LevelNa,
        ConnectKey::AgentHint,
        ConnectKey::AgentSeen,
        ConnectKey::Recheck,
        ConnectKey::GenericAgentNote,
        ConnectKey::AgentsConnectHint,
        ConnectKey::SummaryHeading,
        ConnectKey::SummaryChecking,
        ConnectKey::EmptyConnectHint,
    ];
}

pub fn tr_connect(locale: Locale, key: ConnectKey) -> &'static str {
    match locale {
        Locale::Es => connect_es(key),
        Locale::En => connect_en(key),
    }
}

/// [`tr_connect`] with `{n}` substituted.
pub fn tr_connect_n(locale: Locale, key: ConnectKey, n: impl std::fmt::Display) -> String {
    tr_connect(locale, key).replace("{n}", &n.to_string())
}

fn connect_es(key: ConnectKey) -> &'static str {
    match key {
        ConnectKey::Title => "Conectar mi agente",
        ConnectKey::StepOf => "Paso {n} de 3",
        ConnectKey::StepChoose => "Elegir agente",
        ConnectKey::StepConfigure => "Configurar",
        ConnectKey::StepVerify => "Verificar",
        ConnectKey::Back => "Atrás",
        ConnectKey::Next => "Siguiente",
        ConnectKey::Done => "Listo",
        ConnectKey::Close => "Cerrar el asistente",
        ConnectKey::CloseNote => "Cerrar no escribe nada: los cambios solo se hacen con «Aplicar».",
        ConnectKey::ChooseIntro => {
            "Elige el cliente MCP que usarás con Nautaz. La detección solo mira este equipo."
        }
        ConnectKey::GenericName => "Otro cliente MCP",
        ConnectKey::GenericHint => "Comando y JSON para copiar en cualquier cliente MCP.",
        ConnectKey::DetectChecking => "Comprobando…",
        ConnectKey::DetectCli => "CLI encontrada",
        ConnectKey::DetectCliVersion => "CLI encontrada · {n}",
        ConnectKey::DetectConfig => "Configuración encontrada",
        ConnectKey::DetectManual => "Configuración manual",
        ConnectKey::DetectNone => "No detectado",
        ConnectKey::DetectNoneHint => {
            "Puedes configurarlo por proyecto o copiar la configuración a mano."
        }
        ConnectKey::Selected => "Seleccionado",
        ConnectKey::ConfigureIntro => {
            "Revisa el cambio antes de aplicarlo. Nautaz solo toca la entrada «nautaz» del alcance que elijas."
        }
        ConnectKey::ScopeLabel => "Dónde",
        ConnectKey::ScopeUser => "Para mi usuario",
        ConnectKey::ScopeProject => "Solo un proyecto",
        ConnectKey::ProjectLabel => "Carpeta del proyecto",
        ConnectKey::ProjectBrowse => "Buscar…",
        ConnectKey::ProjectUse => "Usar carpeta",
        ConnectKey::ProjectChooserTitle => "Elegir la carpeta del proyecto",
        ConnectKey::ProjectChooserAccept => "Elegir",
        ConnectKey::ProjectHint => "Elige la carpeta del proyecto para ver el cambio.",
        ConnectKey::ChooserUnavailable => {
            "No hay selector de carpetas del sistema: escribe la ruta y pulsa «Usar carpeta»."
        }
        ConnectKey::ChooserFailed => "No se pudo abrir el selector de carpetas. Escribe la ruta.",
        ConnectKey::ChooserNotLocal => "Elige una carpeta de este equipo.",
        ConnectKey::PreviewHeading => "Cambio propuesto",
        ConnectKey::PreviewLoading => "Leyendo la configuración…",
        ConnectKey::TargetFile => "Nautaz edita este archivo:",
        ConnectKey::TargetCli => "Nautaz ejecuta la CLI oficial del cliente (archivo {n}):",
        ConnectKey::TargetCliNoFile => "Nautaz ejecuta la CLI oficial del cliente:",
        ConnectKey::TargetManual => {
            "Nautaz no escribe nada: copia esta configuración en tu cliente MCP."
        }
        ConnectKey::OtherServers => {
            "Otros servidores en este destino: {n}. No se muestran ni se tocan."
        }
        ConnectKey::ForeignHidden => {
            "La entrada «nautaz» existente no se muestra: no la escribió Nautaz."
        }
        ConnectKey::ManualHeading => "Alternativa manual",
        ConnectKey::StateAbsent => "Sin configurar: Nautaz añadirá la entrada «nautaz».",
        ConnectKey::StateOutdated => "La entrada de Nautaz está desactualizada: se actualizará.",
        ConnectKey::StateConfigured => "Configurado: la entrada «nautaz» es la de Nautaz.",
        ConnectKey::StateForeign => {
            "Ya hay una entrada «nautaz» que no escribió Nautaz. Se conserva tal cual."
        }
        ConnectKey::StateManual => "Este cliente se configura a mano.",
        ConnectKey::Apply => "Aplicar",
        ConnectKey::Applying => "Aplicando…",
        ConnectKey::Copy => "Copiar alternativa manual",
        ConnectKey::Copied => "Copiado al portapapeles.",
        ConnectKey::Revert => "Revertir mi cambio",
        ConnectKey::Reverting => "Revirtiendo…",
        ConnectKey::ApplyDisabledUnchanged => "Ya está aplicado.",
        ConnectKey::ApplyDisabledConflict => "Hay un conflicto: no se escribe nada.",
        ConnectKey::ApplyDisabledError => "No se puede aplicar: revisa el aviso.",
        ConnectKey::RevertDisabled => "Solo se revierte la entrada que escribió Nautaz.",
        ConnectKey::ResultCreate => "Hecho: entrada «nautaz» añadida.",
        ConnectKey::ResultUpdate => "Hecho: entrada «nautaz» actualizada.",
        ConnectKey::ResultUnchanged => "Ya estaba aplicado: no se escribió nada.",
        ConnectKey::ResultRemove => "Hecho: se quitó la entrada de Nautaz.",
        ConnectKey::ResultNothing => "No había nada que revertir.",
        ConnectKey::ErrConflict => {
            "Ya existe una entrada «nautaz» que no escribió Nautaz. No se cambió nada."
        }
        ConnectKey::ErrConflictAction => "Quítala o renómbrala tú, o copia la alternativa manual.",
        ConnectKey::ErrInvalid => "El archivo no es JSON válido. No se cambió nada.",
        ConnectKey::ErrInvalidAction => "Corrígelo a mano o copia la alternativa manual.",
        ConnectKey::ErrChanged => "El destino cambió desde la vista previa. No se cambió nada.",
        ConnectKey::ErrChangedAction => "Revisa el cambio propuesto otra vez y vuelve a aplicar.",
        ConnectKey::ErrRevertConflict => {
            "La entrada «nautaz» ya no es la que escribió Nautaz. No se cambió nada."
        }
        ConnectKey::ErrRevertConflictAction => "Edítala o quítala tú si ya no la quieres.",
        ConnectKey::ErrCliMissing => "No se encontró la orden «{n}» en el PATH.",
        ConnectKey::ErrCliMissingAction => {
            "Instálala, elige el alcance de proyecto si lo hay, o copia la alternativa manual."
        }
        ConnectKey::ErrCliFailed => "La CLI del cliente devolvió un error.",
        ConnectKey::ErrCliFailedAction => {
            "Ejecuta la alternativa manual en una terminal para ver el error completo."
        }
        ConnectKey::ErrScope => "Nautaz no gestiona este alcance.",
        ConnectKey::ErrScopeAction => "Copia la alternativa manual.",
        ConnectKey::ErrProject => "La carpeta del proyecto no existe.",
        ConnectKey::ErrProjectAction => "Elige una carpeta existente.",
        ConnectKey::ErrWrite => "No se pudo escribir el archivo. No se cambió nada.",
        ConnectKey::ErrWriteAction => {
            "Revisa los permisos de la carpeta o copia la alternativa manual."
        }
        ConnectKey::ErrExecutable => "No se encontró el ejecutable de Nautaz.",
        ConnectKey::ErrExecutableAction => {
            "Abre Nautaz desde su instalación (paquete, AppImage o carpeta del build)."
        }
        ConnectKey::ErrEndpoint => "Nautaz no responde en su socket.",
        ConnectKey::ErrEndpointAction => {
            "Comprueba que la ventana sirve el socket (Ajustes › Ventana) o arranca «nautaz serve»."
        }
        ConnectKey::ErrMcp => "El servidor MCP de Nautaz no arrancó o no respondió.",
        ConnectKey::ErrMcpAction => "Ejecuta «nautaz mcp» en una terminal para ver el error.",
        ConnectKey::ErrMcpTools => "Al servidor MCP le faltan herramientas.",
        ConnectKey::ErrMcpToolsAction => "Actualiza Nautaz y vuelve a comprobar.",
        ConnectKey::ErrIsolated => "La prueba aislada no leyó el marcador de la página local.",
        ConnectKey::ErrIsolatedAction => "Reinicia Nautaz y vuelve a comprobar.",
        ConnectKey::ErrUnavailable => "El asistente no está disponible en esta compilación.",
        ConnectKey::ErrUnavailableAction => {
            "Usa «nautaz connect» y «nautaz doctor» en una terminal."
        }
        ConnectKey::ErrOther => "No se pudo completar ({n}).",
        ConnectKey::ErrOtherAction => {
            "Inténtalo de nuevo; si sigue, usa «nautaz connect» en una terminal."
        }
        ConnectKey::VerifyIntro => {
            "Nautaz comprueba el servidor por etapas. La prueba aislada abre un espacio propio con una página local y lo cierra al terminar."
        }
        ConnectKey::RunChecks => "Comprobar",
        ConnectKey::RunAgain => "Comprobar otra vez",
        ConnectKey::StageExecutable => "Ejecutable",
        ConnectKey::StageEndpoint => "Conexión con Nautaz",
        ConnectKey::StageMcp => "Negociación MCP",
        ConnectKey::StageIsolated => "Prueba aislada",
        ConnectKey::StageWaiting => "En espera",
        ConnectKey::StageRunning => "Comprobando…",
        ConnectKey::StagePass => "Correcto",
        ConnectKey::StageFail => "Falló",
        ConnectKey::StageSkip => "Omitida",
        ConnectKey::DetailTools => "{n} herramientas",
        ConnectKey::DetailMarker => "Marcador leído en {n} ms.",
        ConnectKey::DetailMarkerClosed => "Marcador leído en {n} ms; espacio de prueba cerrado.",
        ConnectKey::DetailEndpointEnv => {
            "un agente que arranque Nautaz sin XDG_RUNTIME_DIR buscaría otro socket; vuelve a aplicar la conexión para fijarlo con --socket."
        }
        ConnectKey::SkipNoBrowser => "Esta compilación no tiene navegador.",
        ConnectKey::SkipEndpoint => "Nautaz no responde en su socket.",
        ConnectKey::SkipEarlier => "Falló una etapa anterior.",
        ConnectKey::LevelsHeading => "Estado",
        ConnectKey::LevelConfigured => "Configurado",
        ConnectKey::LevelServer => "Servidor comprobado",
        ConnectKey::LevelAgent => "Agente conectado",
        ConnectKey::LevelYes => "Sí",
        ConnectKey::LevelNo => "No",
        ConnectKey::LevelNotChecked => "Sin comprobar",
        ConnectKey::LevelWaiting => "Esperando una llamada del agente",
        ConnectKey::LevelNa => "No aplica",
        ConnectKey::AgentHint => {
            "Abre {n} y pídele cualquier cosa con Nautaz, por ejemplo «abre example.com con Nautaz»."
        }
        ConnectKey::AgentSeen => "Llamada recibida de {n}.",
        ConnectKey::Recheck => "Volver a mirar",
        ConnectKey::GenericAgentNote => {
            "Con un cliente genérico Nautaz no sabe qué nombre usa: su llamada aparece en Ajustes › Agentes."
        }
        ConnectKey::AgentsConnectHint => {
            "Configura un cliente MCP en tres pasos y comprueba que llega a Nautaz."
        }
        ConnectKey::SummaryHeading => "Clientes en este equipo",
        ConnectKey::SummaryChecking => "Comprobando clientes…",
        ConnectKey::EmptyConnectHint => {
            "Configura Claude Code, Codex, Cursor u otro cliente MCP sin editar JSON."
        }
    }
}

fn connect_en(key: ConnectKey) -> &'static str {
    match key {
        ConnectKey::Title => "Connect my agent",
        ConnectKey::StepOf => "Step {n} of 3",
        ConnectKey::StepChoose => "Choose agent",
        ConnectKey::StepConfigure => "Configure",
        ConnectKey::StepVerify => "Verify",
        ConnectKey::Back => "Back",
        ConnectKey::Next => "Next",
        ConnectKey::Done => "Done",
        ConnectKey::Close => "Close the assistant",
        ConnectKey::CloseNote => "Closing writes nothing: changes only happen with “Apply”.",
        ConnectKey::ChooseIntro => {
            "Choose the MCP client you will use with Nautaz. Detection only looks at this computer."
        }
        ConnectKey::GenericName => "Other MCP client",
        ConnectKey::GenericHint => "Command and JSON to copy into any MCP client.",
        ConnectKey::DetectChecking => "Checking…",
        ConnectKey::DetectCli => "CLI found",
        ConnectKey::DetectCliVersion => "CLI found · {n}",
        ConnectKey::DetectConfig => "Configuration found",
        ConnectKey::DetectManual => "Manual configuration",
        ConnectKey::DetectNone => "Not detected",
        ConnectKey::DetectNoneHint => {
            "You can set it up per project or copy the configuration by hand."
        }
        ConnectKey::Selected => "Selected",
        ConnectKey::ConfigureIntro => {
            "Review the change before applying it. Nautaz only touches the “nautaz” entry of the scope you choose."
        }
        ConnectKey::ScopeLabel => "Where",
        ConnectKey::ScopeUser => "For my user",
        ConnectKey::ScopeProject => "One project only",
        ConnectKey::ProjectLabel => "Project folder",
        ConnectKey::ProjectBrowse => "Browse…",
        ConnectKey::ProjectUse => "Use folder",
        ConnectKey::ProjectChooserTitle => "Choose the project folder",
        ConnectKey::ProjectChooserAccept => "Choose",
        ConnectKey::ProjectHint => "Choose the project folder to see the change.",
        ConnectKey::ChooserUnavailable => {
            "No system folder chooser: type the path and press “Use folder”."
        }
        ConnectKey::ChooserFailed => "The folder chooser could not open. Type the path.",
        ConnectKey::ChooserNotLocal => "Choose a folder on this computer.",
        ConnectKey::PreviewHeading => "Proposed change",
        ConnectKey::PreviewLoading => "Reading the configuration…",
        ConnectKey::TargetFile => "Nautaz edits this file:",
        ConnectKey::TargetCli => "Nautaz runs the client's official CLI (file {n}):",
        ConnectKey::TargetCliNoFile => "Nautaz runs the client's official CLI:",
        ConnectKey::TargetManual => {
            "Nautaz writes nothing: copy this configuration into your MCP client."
        }
        ConnectKey::OtherServers => "Other servers in this target: {n}. Never shown or touched.",
        ConnectKey::ForeignHidden => {
            "The existing “nautaz” entry is not shown: Nautaz did not write it."
        }
        ConnectKey::ManualHeading => "Manual alternative",
        ConnectKey::StateAbsent => "Not configured: Nautaz will add the “nautaz” entry.",
        ConnectKey::StateOutdated => "Nautaz's entry is out of date: it will be updated.",
        ConnectKey::StateConfigured => "Configured: the “nautaz” entry is Nautaz's.",
        ConnectKey::StateForeign => {
            "There is already a “nautaz” entry that Nautaz did not write. It is kept as it is."
        }
        ConnectKey::StateManual => "This client is set up by hand.",
        ConnectKey::Apply => "Apply",
        ConnectKey::Applying => "Applying…",
        ConnectKey::Copy => "Copy manual alternative",
        ConnectKey::Copied => "Copied to the clipboard.",
        ConnectKey::Revert => "Revert my change",
        ConnectKey::Reverting => "Reverting…",
        ConnectKey::ApplyDisabledUnchanged => "Already applied.",
        ConnectKey::ApplyDisabledConflict => "There is a conflict: nothing is written.",
        ConnectKey::ApplyDisabledError => "Cannot apply: see the notice.",
        ConnectKey::RevertDisabled => "Only the entry Nautaz wrote can be reverted.",
        ConnectKey::ResultCreate => "Done: “nautaz” entry added.",
        ConnectKey::ResultUpdate => "Done: “nautaz” entry updated.",
        ConnectKey::ResultUnchanged => "Already applied: nothing was written.",
        ConnectKey::ResultRemove => "Done: Nautaz's entry was removed.",
        ConnectKey::ResultNothing => "There was nothing to revert.",
        ConnectKey::ErrConflict => {
            "A “nautaz” entry that Nautaz did not write already exists. Nothing was changed."
        }
        ConnectKey::ErrConflictAction => {
            "Remove or rename it yourself, or copy the manual alternative."
        }
        ConnectKey::ErrInvalid => "The file is not valid JSON. Nothing was changed.",
        ConnectKey::ErrInvalidAction => "Fix it by hand or copy the manual alternative.",
        ConnectKey::ErrChanged => "The target changed since the preview. Nothing was changed.",
        ConnectKey::ErrChangedAction => "Review the proposed change again and apply again.",
        ConnectKey::ErrRevertConflict => {
            "The “nautaz” entry is no longer the one Nautaz wrote. Nothing was changed."
        }
        ConnectKey::ErrRevertConflictAction => {
            "Edit or remove it yourself if you no longer want it."
        }
        ConnectKey::ErrCliMissing => "The “{n}” command was not found on PATH.",
        ConnectKey::ErrCliMissingAction => {
            "Install it, choose the project scope if there is one, or copy the manual alternative."
        }
        ConnectKey::ErrCliFailed => "The client's CLI returned an error.",
        ConnectKey::ErrCliFailedAction => {
            "Run the manual alternative in a terminal to see the full error."
        }
        ConnectKey::ErrScope => "Nautaz does not manage this scope.",
        ConnectKey::ErrScopeAction => "Copy the manual alternative.",
        ConnectKey::ErrProject => "The project folder does not exist.",
        ConnectKey::ErrProjectAction => "Choose an existing folder.",
        ConnectKey::ErrWrite => "The file could not be written. Nothing was changed.",
        ConnectKey::ErrWriteAction => {
            "Check the folder permissions or copy the manual alternative."
        }
        ConnectKey::ErrExecutable => "The Nautaz executable was not found.",
        ConnectKey::ErrExecutableAction => {
            "Open Nautaz from its installation (package, AppImage or build folder)."
        }
        ConnectKey::ErrEndpoint => "Nautaz does not answer on its socket.",
        ConnectKey::ErrEndpointAction => {
            "Check that the window serves the socket (Settings › Window) or start “nautaz serve”."
        }
        ConnectKey::ErrMcp => "The Nautaz MCP server did not start or did not answer.",
        ConnectKey::ErrMcpAction => "Run “nautaz mcp” in a terminal to see the error.",
        ConnectKey::ErrMcpTools => "The MCP server is missing tools.",
        ConnectKey::ErrMcpToolsAction => "Update Nautaz and check again.",
        ConnectKey::ErrIsolated => "The isolated test did not read the local page's marker.",
        ConnectKey::ErrIsolatedAction => "Restart Nautaz and check again.",
        ConnectKey::ErrUnavailable => "The assistant is not available in this build.",
        ConnectKey::ErrUnavailableAction => {
            "Use “nautaz connect” and “nautaz doctor” in a terminal."
        }
        ConnectKey::ErrOther => "Could not complete ({n}).",
        ConnectKey::ErrOtherAction => {
            "Try again; if it persists, use “nautaz connect” in a terminal."
        }
        ConnectKey::VerifyIntro => {
            "Nautaz checks the server in stages. The isolated test opens its own space with a local page and closes it when done."
        }
        ConnectKey::RunChecks => "Run checks",
        ConnectKey::RunAgain => "Check again",
        ConnectKey::StageExecutable => "Executable",
        ConnectKey::StageEndpoint => "Nautaz endpoint",
        ConnectKey::StageMcp => "MCP handshake",
        ConnectKey::StageIsolated => "Isolated test",
        ConnectKey::StageWaiting => "Waiting",
        ConnectKey::StageRunning => "Checking…",
        ConnectKey::StagePass => "Passed",
        ConnectKey::StageFail => "Failed",
        ConnectKey::StageSkip => "Skipped",
        ConnectKey::DetailTools => "{n} tools",
        ConnectKey::DetailMarker => "Marker read in {n} ms.",
        ConnectKey::DetailMarkerClosed => "Marker read in {n} ms; test space closed.",
        ConnectKey::DetailEndpointEnv => {
            "an agent that starts Nautaz without XDG_RUNTIME_DIR would look for another socket; apply the connection again to pin it with --socket."
        }
        ConnectKey::SkipNoBrowser => "This build has no browser.",
        ConnectKey::SkipEndpoint => "Nautaz does not answer on its socket.",
        ConnectKey::SkipEarlier => "An earlier stage failed.",
        ConnectKey::LevelsHeading => "Status",
        ConnectKey::LevelConfigured => "Configured",
        ConnectKey::LevelServer => "Server checked",
        ConnectKey::LevelAgent => "Agent connected",
        ConnectKey::LevelYes => "Yes",
        ConnectKey::LevelNo => "No",
        ConnectKey::LevelNotChecked => "Not checked",
        ConnectKey::LevelWaiting => "Waiting for a call from the agent",
        ConnectKey::LevelNa => "Not applicable",
        ConnectKey::AgentHint => {
            "Open {n} and ask it anything with Nautaz, for example “open example.com with Nautaz”."
        }
        ConnectKey::AgentSeen => "Call received from {n}.",
        ConnectKey::Recheck => "Look again",
        ConnectKey::GenericAgentNote => {
            "With a generic client Nautaz does not know the name it uses: its call shows in Settings › Agents."
        }
        ConnectKey::AgentsConnectHint => {
            "Set up an MCP client in three steps and check that it reaches Nautaz."
        }
        ConnectKey::SummaryHeading => "Clients on this computer",
        ConnectKey::SummaryChecking => "Checking clients…",
        ConnectKey::EmptyConnectHint => {
            "Set up Claude Code, Codex, Cursor or another MCP client without editing JSON."
        }
    }
}

#[cfg(test)]
mod connect_tests {
    use super::*;

    #[test]
    fn s042_every_connect_key_is_translated_with_the_same_placeholders() {
        for key in ConnectKey::ALL {
            for locale in Locale::ALL {
                assert!(
                    !tr_connect(locale, key).trim().is_empty(),
                    "{key:?} {locale:?}"
                );
            }
            assert_eq!(
                tr_connect(Locale::Es, key).contains("{n}"),
                tr_connect(Locale::En, key).contains("{n}"),
                "{key:?}"
            );
        }
    }
}

#[cfg(test)]
mod brand_tests {
    use super::*;

    #[test]
    fn every_brand_key_is_translated_with_the_same_placeholders() {
        for key in BrandKey::ALL {
            for locale in Locale::ALL {
                assert!(
                    !tr_brand(locale, key).trim().is_empty(),
                    "{key:?} {locale:?}"
                );
            }
            for placeholder in ["{n}", "{fg}", "{bg}"] {
                assert_eq!(
                    tr_brand(Locale::Es, key).contains(placeholder),
                    tr_brand(Locale::En, key).contains(placeholder),
                    "{key:?} {placeholder}"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn lc_all_wins_over_lc_messages_and_lang() {
        let get = env(&[
            ("LC_ALL", "en_US.UTF-8"),
            ("LC_MESSAGES", "es_ES.UTF-8"),
            ("LANG", "es_ES.UTF-8"),
        ]);
        assert_eq!(system_locale(get), Locale::En);
    }

    #[test]
    fn lc_messages_wins_over_lang() {
        let get = env(&[("LC_MESSAGES", "en_GB.UTF-8"), ("LANG", "es_MX.UTF-8")]);
        assert_eq!(system_locale(get), Locale::En);
    }

    #[test]
    fn empty_variables_are_skipped() {
        let get = env(&[
            ("LC_ALL", ""),
            ("LC_MESSAGES", " "),
            ("LANG", "en_US.UTF-8"),
        ]);
        assert_eq!(system_locale(get), Locale::En);
    }

    #[test]
    fn language_first_entry_is_the_last_fallback() {
        assert_eq!(system_locale(env(&[("LANGUAGE", "en_US:es")])), Locale::En);
        assert_eq!(system_locale(env(&[("LANGUAGE", ":es:en")])), Locale::Es);
        // LANG is preferred over LANGUAGE.
        let get = env(&[("LANG", "es_ES.UTF-8"), ("LANGUAGE", "en")]);
        assert_eq!(system_locale(get), Locale::Es);
    }

    #[test]
    fn unsupported_or_missing_languages_fall_back_to_spanish() {
        assert_eq!(system_locale(env(&[("LANG", "fr_FR.UTF-8")])), Locale::Es);
        assert_eq!(system_locale(env(&[("LC_ALL", "C")])), Locale::Es);
        assert_eq!(system_locale(env(&[("LANG", "POSIX")])), Locale::Es);
        assert_eq!(system_locale(env(&[])), Locale::Es);
    }

    #[test]
    fn tags_parse_posix_and_bcp47_forms() {
        assert_eq!(Locale::from_tag("es"), Some(Locale::Es));
        assert_eq!(Locale::from_tag("es_ES.UTF-8@euro"), Some(Locale::Es));
        assert_eq!(Locale::from_tag("EN-us"), Some(Locale::En));
        assert_eq!(Locale::from_tag("en.UTF-8"), Some(Locale::En));
        assert_eq!(Locale::from_tag("est"), None);
        assert_eq!(Locale::from_tag("eng"), None);
        assert_eq!(Locale::from_tag(""), None);
    }

    #[test]
    fn every_key_renders_non_empty_in_both_locales() {
        for locale in Locale::ALL {
            for key in Key::ALL {
                assert!(
                    !tr(locale, key).trim().is_empty(),
                    "{key:?} is empty in {locale:?}"
                );
            }
        }
    }

    #[test]
    fn placeholders_match_across_locales() {
        for key in Key::ALL {
            for placeholder in ["{n}", "{next}"] {
                assert_eq!(
                    tr(Locale::Es, key).contains(placeholder),
                    tr(Locale::En, key).contains(placeholder),
                    "{key:?} placeholder {placeholder} differs"
                );
            }
        }
    }

    #[test]
    fn active_spaces_is_plural_aware() {
        assert_eq!(active_spaces(Locale::Es, 1), "1 espacio activo");
        assert_eq!(active_spaces(Locale::Es, 2), "2 espacios activos");
        assert_eq!(active_spaces(Locale::En, 0), "0 active spaces");
        assert_eq!(active_spaces(Locale::En, 1), "1 active space");
    }
}
