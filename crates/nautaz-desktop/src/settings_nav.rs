//! Pure model of the «Ajustes» / «Settings» modal navigation: the sections, their order
//! and groups, the search over the translated labels of each section (case and diacritic
//! insensitive), which section stays selected while filtering, the modal size and when
//! the navigation column becomes icon-only. The window only lays it out (`prefs_ui.rs`).
//!
//! Adding a section (as «Agentes» and «Perfiles de QA» of spec 042-B, first in group 2) is
//! one variant here (in `ALL`, `id`, `group`, `title_key`, `keywords`) plus one draw
//! function in `prefs_ui.rs`.

use crate::i18n::{Key, Locale, tr};

/// Default modal size and the margin it keeps from the window edges.
pub const MODAL_WIDTH: f32 = 880.0;
pub const MODAL_HEIGHT: f32 = 640.0;
pub const MODAL_MARGIN: f32 = 24.0;
/// Width of the navigation column (labels) and of the icon-only column.
pub const NAV_WIDTH: f32 = 252.0;
pub const NAV_ICON_WIDTH: f32 = 56.0;
/// Below this modal width the navigation shows icons only (tooltips + accessible names).
pub const ICON_ONLY_BELOW: f32 = 640.0;

/// One page of the settings modal, in navigation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Section {
    #[default]
    Appearance,
    Window,
    /// Spec 043-A: the viewport presets of «Grupo responsive».
    Viewports,
    /// Spec 056: installed browser engines and the defaults.
    Engines,
    /// Spec 042-B: connected clients (pause, resume, revoke).
    Agents,
    /// Spec 054: the agent activity glow over the page panels.
    AgentGlow,
    /// Spec 042-B: named persistent QA profiles.
    Profiles,
    Sessions,
    /// Spec 052: the stored credentials of `login` (user-only management).
    Credentials,
    Recordings,
    Data,
    /// Spec 044-A: saved report brands.
    Reports,
    /// Spec 059: new versions of Nautaz.
    Updates,
    Shortcuts,
}

impl Section {
    /// Navigation order (groups are contiguous).
    pub const ALL: [Section; 14] = [
        Section::Appearance,
        Section::Window,
        Section::Viewports,
        Section::Engines,
        Section::Agents,
        Section::AgentGlow,
        Section::Profiles,
        Section::Sessions,
        Section::Credentials,
        Section::Recordings,
        Section::Data,
        Section::Reports,
        Section::Updates,
        Section::Shortcuts,
    ];

    /// Stable id of the `ui.view` test hook.
    pub fn id(self) -> &'static str {
        match self {
            Section::Appearance => "appearance",
            Section::Window => "window",
            Section::Viewports => "viewports",
            Section::Engines => "engines",
            Section::Agents => "agents",
            Section::AgentGlow => "agentActivity",
            Section::Profiles => "profiles",
            Section::Sessions => "sessions",
            Section::Credentials => "credentials",
            Section::Recordings => "recordings",
            Section::Data => "data",
            Section::Reports => "reports",
            Section::Updates => "updates",
            Section::Shortcuts => "shortcuts",
        }
    }

    pub fn parse(id: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.id() == id)
    }

    /// Navigation group; a divider separates consecutive groups.
    pub fn group(self) -> u8 {
        match self {
            Section::Appearance | Section::Window | Section::Viewports => 0,
            Section::Engines
            | Section::Agents
            | Section::AgentGlow
            | Section::Profiles
            | Section::Sessions
            | Section::Credentials
            | Section::Recordings
            | Section::Data
            | Section::Reports => 1,
            Section::Updates | Section::Shortcuts => 2,
        }
    }

    pub fn title_key(self) -> Key {
        match self {
            Section::Appearance => Key::PrefsAppearance,
            Section::Window => Key::SettingsNavWindow,
            Section::Viewports => Key::SettingsNavViewports,
            Section::Engines => Key::SettingsNavEngines,
            Section::Agents => Key::SettingsNavAgents,
            Section::AgentGlow => Key::SettingsNavAgentGlow,
            Section::Profiles => Key::SettingsNavProfiles,
            Section::Sessions => Key::SettingsNavSessions,
            Section::Credentials => Key::SettingsNavCredentials,
            Section::Recordings => Key::ArtifactsSection,
            Section::Data => Key::SettingsNavData,
            Section::Reports => Key::SettingsNavReports,
            Section::Updates => Key::SettingsNavUpdates,
            Section::Shortcuts => Key::ShortcutsHeading,
        }
    }

    /// Labels of the section's rows the search also matches.
    pub fn keywords(self) -> &'static [Key] {
        match self {
            Section::Appearance => &[
                Key::SettingsTheme,
                Key::ThemeSystem,
                Key::ThemeLight,
                Key::ThemeDark,
                Key::SettingsLanguage,
            ],
            Section::Window => &[
                Key::MonitorMenuTitle,
                Key::MonitorCursor,
                Key::PrefsMoveNow,
                Key::Distribution,
                Key::DistributionAuto,
                Key::DistributionGrid,
                Key::DistributionMixed,
                Key::PrefsSidebarCollapsed,
            ],
            Section::Viewports => &[
                Key::GroupCreate,
                Key::PresetMobile,
                Key::PresetTablet,
                Key::PresetDesktop,
                Key::ViewportsWidth,
                Key::ViewportsHeight,
                Key::ViewportsTouch,
            ],
            Section::Engines => &[
                Key::EnginesKeywordBrowsers,
                Key::EnginesKeywordInstall,
                Key::EnginesKeywordDefault,
            ],
            Section::Agents => &[
                Key::AgentsPause,
                Key::AgentsResume,
                Key::AgentsRevoke,
                Key::ViaMcp,
                Key::ViaCli,
                Key::HandoffKeyword,
            ],
            Section::AgentGlow => &[
                Key::GlowEnabled,
                Key::GlowHalo,
                Key::GlowDots,
                Key::GlowOrganic,
                Key::GlowMotionHeading,
                Key::GlowColorsHeading,
            ],
            Section::Profiles => &[Key::ProfilesCreate, Key::ProfilesOpen, Key::ProfilesDelete],
            Section::Sessions => &[
                Key::PrefsCookieDefault,
                Key::PrefsCookieAuto,
                Key::SettingsCookieHint,
            ],
            Section::Credentials => &[
                Key::CredentialsKeywordPassword,
                Key::CredentialsKeywordTotp,
                Key::CredentialsKeywordSignIn,
            ],
            Section::Recordings => &[
                Key::ArtifactsFormatHeading,
                Key::SettingsFoldersHeading,
                Key::ArtifactsScreenshots,
                Key::ArtifactsRecordings,
                Key::ArtifactsOpenFolder,
            ],
            Section::Data => &[
                Key::ArtifactsDataHeading,
                Key::ArtifactsState,
                Key::ArtifactsHar,
                Key::ArtifactsTraces,
                Key::ArtifactsOpenFolder,
                Key::UploadsSection,
                Key::UploadsPerFile,
                Key::UploadsTotal,
            ],
            Section::Reports => &[
                Key::ReportsBrandsKeyword,
                Key::ReportsLogoKeyword,
                Key::ReportsLanguageKeyword,
            ],
            Section::Updates => &[Key::UpdatesKeyword],
            Section::Shortcuts => &[
                Key::ShortcutInspector,
                Key::ShortcutTabs,
                Key::ShortcutSidebar,
                Key::ShortcutFocus,
                Key::ShortcutEscape,
                Key::ShortcutSpaces,
                Key::ShortcutTab,
                Key::ShortcutArrows,
            ],
        }
    }

    /// Whether every word of `query` appears in the section title or one of its row
    /// labels (current locale only). An empty query matches everything.
    pub fn matches(self, locale: Locale, query: &str) -> bool {
        let haystack: Vec<String> = std::iter::once(self.title_key())
            .chain(self.keywords().iter().copied())
            .map(|key| fold(tr(locale, key)))
            .collect();
        fold(query)
            .split_whitespace()
            .all(|word| haystack.iter().any(|text| text.contains(word)))
    }
}

/// Lower case without diacritics (`Grabación` → `grabacion`, `Ñ` → `n`).
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Sections shown in the navigation for `query`, in order.
pub fn visible(locale: Locale, query: &str) -> Vec<Section> {
    Section::ALL
        .into_iter()
        .filter(|s| s.matches(locale, query))
        .collect()
}

/// The section to show: the current one while it is visible, else the first match.
pub fn reselect(current: Section, visible: &[Section]) -> Option<Section> {
    if visible.contains(&current) {
        Some(current)
    } else {
        visible.first().copied()
    }
}

/// The visible section `delta` steps from `current` (Up/Down), clamped to the ends.
pub fn step(visible: &[Section], current: Section, delta: i32) -> Option<Section> {
    let index = visible.iter().position(|s| *s == current)? as i32;
    let next = (index + delta).clamp(0, visible.len() as i32 - 1);
    visible.get(next as usize).copied()
}

/// Modal size for a window of `width × height`: the default, clamped to the window
/// minus the margin on each side.
pub fn modal_size(width: f32, height: f32) -> (f32, f32) {
    (
        MODAL_WIDTH.min(width - 2.0 * MODAL_MARGIN).max(0.0),
        MODAL_HEIGHT.min(height - 2.0 * MODAL_MARGIN).max(0.0),
    )
}

/// Whether a modal this wide shows the navigation as icons only.
pub fn icon_only(modal_width: f32) -> bool {
    modal_width < ICON_ONLY_BELOW
}

/// Width of the navigation column for a modal this wide.
pub fn nav_width(modal_width: f32) -> f32 {
    if icon_only(modal_width) {
        NAV_ICON_WIDTH
    } else {
        NAV_WIDTH
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_have_stable_ids_order_and_groups() {
        let ids: Vec<&str> = Section::ALL.iter().map(|s| s.id()).collect();
        assert_eq!(
            ids,
            [
                "appearance",
                "window",
                "viewports",
                "engines",
                "agents",
                "agentActivity",
                "profiles",
                "sessions",
                "credentials",
                "recordings",
                "data",
                "reports",
                "updates",
                "shortcuts"
            ]
        );
        for section in Section::ALL {
            assert_eq!(Section::parse(section.id()), Some(section));
        }
        assert_eq!(Section::parse("agents"), Some(Section::Agents));
        assert_eq!(Section::parse("connections"), None);
        let groups: Vec<u8> = Section::ALL.iter().map(|s| s.group()).collect();
        assert_eq!(groups, [0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2]);
        // Groups are contiguous (one divider between consecutive groups).
        assert!(groups.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(Section::default(), Section::Appearance);
    }

    #[test]
    fn titles_are_translated_in_both_locales() {
        assert_eq!(tr(Locale::Es, Section::Window.title_key()), "Ventana");
        assert_eq!(tr(Locale::En, Section::Data.title_key()), "Data and files");
        assert_eq!(tr(Locale::Es, Section::Sessions.title_key()), "Sesiones");
        assert_eq!(
            tr(Locale::Es, Section::Recordings.title_key()),
            "Grabaciones y capturas"
        );
    }

    #[test]
    fn fold_ignores_case_and_diacritics() {
        assert_eq!(fold("Grabación"), "grabacion");
        assert_eq!(fold("PESTAÑAS Ü"), "pestanas u");
        assert_eq!(fold("Trazas"), "trazas");
    }

    #[test]
    fn search_matches_titles_and_row_labels() {
        use Section::*;
        assert_eq!(visible(Locale::Es, ""), Section::ALL.to_vec());
        assert_eq!(visible(Locale::Es, "  "), Section::ALL.to_vec());
        assert_eq!(visible(Locale::Es, "carpeta"), [Recordings, Data]);
        assert_eq!(visible(Locale::Es, "tema"), [Appearance]);
        assert_eq!(visible(Locale::Es, "monitor"), [Window]);
        assert_eq!(visible(Locale::Es, "APARIENCIA"), [Appearance]);
        assert_eq!(visible(Locale::Es, "grabacion"), [Recordings]);
        assert_eq!(visible(Locale::Es, "perfil"), [Profiles, Sessions]);
        assert_eq!(visible(Locale::Es, "revocar"), [Agents]);
        assert_eq!(visible(Locale::En, "agents"), [Agents]);
        // Spec 053: the handoff notification switch lives in «Agentes».
        assert_eq!(visible(Locale::Es, "notificacion"), [Agents]);
        assert_eq!(visible(Locale::En, "handoff"), [Agents]);
        assert_eq!(visible(Locale::Es, "har"), [Data]);
        assert_eq!(visible(Locale::Es, "inspector"), [Shortcuts]);
        // Spec 044-A: report brands.
        assert_eq!(visible(Locale::Es, "marca logo color"), [Reports]);
        assert_eq!(visible(Locale::Es, "informe"), [Reports]);
        assert_eq!(visible(Locale::En, "report brand"), [Reports]);
        // Spec 052: stored credentials.
        assert_eq!(visible(Locale::Es, "contrasena"), [Credentials]);
        assert_eq!(visible(Locale::Es, "credenciales"), [Credentials]);
        assert_eq!(visible(Locale::En, "totp"), [Credentials]);
        // Spec 056: web engines.
        assert_eq!(visible(Locale::Es, "chromium"), [Engines]);
        assert_eq!(visible(Locale::Es, "motores"), [Engines]);
        assert_eq!(visible(Locale::En, "install engine"), [Engines]);
        // Spec 059: updates.
        assert_eq!(visible(Locale::Es, "version nueva"), [Updates]);
        assert_eq!(visible(Locale::En, "update"), [Updates]);
        // Spec 054: the agent activity glow.
        assert_eq!(visible(Locale::Es, "halo"), [AgentGlow]);
        assert_eq!(visible(Locale::Es, "micropuntos"), [AgentGlow]);
        assert_eq!(visible(Locale::En, "organic motion"), [AgentGlow]);
        assert_eq!(visible(Locale::Es, "actividad del agente"), [AgentGlow]);
        // Every word must match (in any label of the section).
        assert_eq!(visible(Locale::Es, "abrir carpeta capturas"), [Recordings]);
        assert!(visible(Locale::Es, "zzz").is_empty());
        // Current locale only.
        assert_eq!(visible(Locale::En, "folder"), [Recordings, Data]);
        assert_eq!(visible(Locale::En, "theme"), [Appearance]);
        assert!(visible(Locale::En, "carpeta").is_empty());
    }

    #[test]
    fn selection_falls_back_to_the_first_match() {
        use Section::*;
        assert_eq!(reselect(Data, &[Recordings, Data]), Some(Data));
        assert_eq!(reselect(Appearance, &[Recordings, Data]), Some(Recordings));
        assert_eq!(reselect(Appearance, &[]), None);
    }

    #[test]
    fn up_and_down_move_between_visible_sections() {
        use Section::*;
        let all = Section::ALL;
        assert_eq!(step(&all, Appearance, 1), Some(Window));
        assert_eq!(step(&all, Window, -1), Some(Appearance));
        assert_eq!(step(&all, Appearance, -1), Some(Appearance));
        assert_eq!(step(&all, Shortcuts, 1), Some(Shortcuts));
        assert_eq!(step(&[Recordings, Data], Recordings, 1), Some(Data));
        assert_eq!(step(&[Recordings, Data], Window, 1), None);
    }

    #[test]
    fn modal_size_is_clamped_to_the_window_with_a_margin() {
        assert_eq!(modal_size(1400.0, 900.0), (880.0, 640.0));
        assert_eq!(modal_size(800.0, 500.0), (752.0, 452.0));
        assert_eq!(modal_size(20.0, 20.0), (0.0, 0.0));
    }

    #[test]
    fn narrow_modals_show_an_icon_only_navigation() {
        assert!(!icon_only(880.0));
        assert!(!icon_only(640.0));
        assert!(icon_only(639.0));
        assert_eq!(nav_width(880.0), NAV_WIDTH);
        assert_eq!(nav_width(560.0), NAV_ICON_WIDTH);
    }
}
