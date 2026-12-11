//! Persistent desktop preferences: theme and UI language of the Nautaz frame.
//!
//! File: `$NAUTAZ_CONFIG_DIR/desktop.json` (tests), else
//! `$XDG_CONFIG_HOME/nautaz/desktop.json`, else `~/.config/nautaz/desktop.json`
//! (`%APPDATA%\nautaz\desktop.json` when only `APPDATA` exists).
//! Format: `{"version":1,"theme":"system|light|dark","locale":"system|es|en"}`,
//! plus `"monitor":"<connector>|primary"` (spec 013) only when it is not the
//! default `cursor`, so files written before 013 stay unchanged. Spec 012 adds
//! `"workspace":{"distribution":"auto|grid|mixed","sidebarCollapsed":bool,
//! "sidebarWidth":176..320}`, also written only when it differs from the default.
//! Spec 012 phase B adds `"inspector":{"open":bool,"height":120..640,"tab":"console|
//! network|activity|details","consoleLevel":"all|errors|warnings","networkFailedOnly":bool}`
//! and `"splits":{"<layout shape>":[fractions]}` (at most 32 shapes of 1–8 positive
//! fractions), both omitted while default; older files load with the inspector closed.
//! Spec 054 adds `"agent_activity_glow":{…}` (the agent activity glow, snake_case keys as
//! the person edits them; `agent_glow_model::GlowConfig`), omitted while default. The
//! window re-reads that object when the file changes on disk (`Prefs::reload_agent_glow`),
//! so an edit made outside the window applies without restarting.
//! Writes are atomic (temp + rename), the file is 0600 and its directory 0700.
//! An unreadable, corrupt or unknown-version file yields defaults with a
//! warning; before the next save it is moved aside to `desktop.json.bak`, never
//! silently overwritten. Unknown fields of a v1 file are preserved.
use crate::i18n::{self, Locale};
pub use crate::inspector_model::{InspectorTab, LevelFilter};
pub use crate::monitor::MonitorPref;
pub use crate::workspace::DistributionPref;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
};

pub const FILE_NAME: &str = "desktop.json";
pub const VERSION: u64 = 1;
/// A preferences file is a few dozen bytes; anything larger is not ours.
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemePref::System => "system",
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "system" => Some(ThemePref::System),
            "light" => Some(ThemePref::Light),
            "dark" => Some(ThemePref::Dark),
            _ => None,
        }
    }
    /// Order of the top-bar control: Sistema → Claro → Oscuro → Sistema.
    pub fn next(self) -> Self {
        match self {
            ThemePref::System => ThemePref::Light,
            ThemePref::Light => ThemePref::Dark,
            ThemePref::Dark => ThemePref::System,
        }
    }
    pub fn label_key(self) -> i18n::Key {
        match self {
            ThemePref::System => i18n::Key::ThemeSystem,
            ThemePref::Light => i18n::Key::ThemeLight,
            ThemePref::Dark => i18n::Key::ThemeDark,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocalePref {
    #[default]
    System,
    Es,
    En,
}

impl LocalePref {
    /// Choices of the top-bar language selector, left to right.
    pub const OPTIONS: [LocalePref; 3] = [LocalePref::System, LocalePref::Es, LocalePref::En];

    /// Compact label of the selector button (`Auto`, `ES`, `EN`).
    pub fn short_label(self, ui: Locale) -> String {
        match self {
            LocalePref::System => i18n::tr(ui, i18n::Key::LanguageSystemShort).to_owned(),
            LocalePref::Es => Locale::Es.code().to_uppercase(),
            LocalePref::En => Locale::En.code().to_uppercase(),
        }
    }

    /// Tooltip and accessible name in the UI language `ui`; the System choice
    /// names the language detected from the environment (`system`).
    pub fn tooltip(self, ui: Locale, system: Locale) -> String {
        let name = i18n::tr(
            ui,
            match (self, system) {
                (LocalePref::System, Locale::Es) => i18n::Key::LanguageSystemSpanish,
                (LocalePref::System, Locale::En) => i18n::Key::LanguageSystemEnglish,
                (LocalePref::Es, _) => i18n::Key::LanguageSpanish,
                (LocalePref::En, _) => i18n::Key::LanguageEnglish,
            },
        );
        format!("{}: {name}", i18n::tr(ui, i18n::Key::LanguageTooltip))
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LocalePref::System => "system",
            LocalePref::Es => "es",
            LocalePref::En => "en",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "system" => Some(LocalePref::System),
            "es" => Some(LocalePref::Es),
            "en" => Some(LocalePref::En),
            _ => None,
        }
    }
}

impl From<Locale> for LocalePref {
    fn from(locale: Locale) -> Self {
        match locale {
            Locale::Es => LocalePref::Es,
            Locale::En => LocalePref::En,
        }
    }
}

/// Spec 012: presentation of the observation workspace. Never restores sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspacePrefs {
    pub distribution: DistributionPref,
    pub sidebar_collapsed: bool,
    /// Width of the expanded space list, logical pixels.
    pub sidebar_width: u16,
}

impl Default for WorkspacePrefs {
    fn default() -> Self {
        WorkspacePrefs {
            distribution: DistributionPref::Auto,
            sidebar_collapsed: false,
            sidebar_width: nautaz_theme::density::SIDEBAR_WIDTH as u16,
        }
    }
}

impl WorkspacePrefs {
    pub fn clamp_width(width: f64) -> u16 {
        width.clamp(
            nautaz_theme::density::SIDEBAR_MIN_WIDTH as f64,
            nautaz_theme::density::SIDEBAR_MAX_WIDTH as f64,
        ) as u16
    }

    fn parse(value: Value, warnings: &mut Vec<String>) -> WorkspacePrefs {
        let mut prefs = WorkspacePrefs::default();
        let Value::Object(object) = value else {
            warnings.push(format!("unknown workspace {value}; using defaults"));
            return prefs;
        };
        match object.get("distribution") {
            None => {}
            Some(Value::String(s)) if DistributionPref::parse(s).is_some() => {
                prefs.distribution = DistributionPref::parse(s).unwrap_or_default();
            }
            Some(other) => warnings.push(format!("unknown distribution {other}; using auto")),
        }
        match object.get("sidebarCollapsed") {
            None => {}
            Some(Value::Bool(b)) => prefs.sidebar_collapsed = *b,
            Some(other) => warnings.push(format!("unknown sidebarCollapsed {other}")),
        }
        match object.get("sidebarWidth").map(|v| (v, v.as_f64())) {
            None => {}
            Some((_, Some(width))) if width.is_finite() => {
                prefs.sidebar_width = Self::clamp_width(width);
            }
            Some((other, _)) => warnings.push(format!("unknown sidebarWidth {other}")),
        }
        prefs
    }

    fn to_json(self) -> Value {
        serde_json::json!({
            "distribution": self.distribution.as_str(),
            "sidebarCollapsed": self.sidebar_collapsed,
            "sidebarWidth": self.sidebar_width,
        })
    }
}

/// Spec 012 §10: shared inspector (closed by default, never restores sessions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InspectorPrefs {
    pub open: bool,
    /// Wanted height in logical pixels (the window may give less, spec §13).
    pub height: u16,
    pub tab: InspectorTab,
    pub console_level: LevelFilter,
    pub network_failed_only: bool,
}

impl Default for InspectorPrefs {
    fn default() -> Self {
        InspectorPrefs {
            open: false,
            height: crate::inspector_model::INSPECTOR_DEFAULT_HEIGHT as u16,
            tab: InspectorTab::Console,
            console_level: LevelFilter::All,
            network_failed_only: false,
        }
    }
}

impl InspectorPrefs {
    pub fn clamp_height(height: f64) -> u16 {
        height.clamp(
            crate::inspector_model::INSPECTOR_MIN_HEIGHT as f64,
            crate::inspector_model::INSPECTOR_MAX_HEIGHT as f64,
        ) as u16
    }

    fn parse(value: Value, warnings: &mut Vec<String>) -> InspectorPrefs {
        let mut prefs = InspectorPrefs::default();
        let Value::Object(object) = value else {
            warnings.push(format!("unknown inspector {value}; using defaults"));
            return prefs;
        };
        match object.get("open") {
            None => {}
            Some(Value::Bool(b)) => prefs.open = *b,
            Some(other) => warnings.push(format!("unknown inspector open {other}")),
        }
        match object.get("height").map(|v| (v, v.as_f64())) {
            None => {}
            Some((_, Some(h))) if h.is_finite() => prefs.height = Self::clamp_height(h),
            Some((other, _)) => warnings.push(format!("unknown inspector height {other}")),
        }
        match object.get("tab") {
            None => {}
            Some(Value::String(s)) if InspectorTab::parse(s).is_some() => {
                prefs.tab = InspectorTab::parse(s).unwrap_or_default();
            }
            Some(other) => warnings.push(format!("unknown inspector tab {other}; using console")),
        }
        match object.get("consoleLevel") {
            None => {}
            Some(Value::String(s)) if LevelFilter::parse(s).is_some() => {
                prefs.console_level = LevelFilter::parse(s).unwrap_or_default();
            }
            Some(other) => warnings.push(format!("unknown consoleLevel {other}; using all")),
        }
        match object.get("networkFailedOnly") {
            None => {}
            Some(Value::Bool(b)) => prefs.network_failed_only = *b,
            Some(other) => warnings.push(format!("unknown networkFailedOnly {other}")),
        }
        prefs
    }

    fn to_json(self) -> Value {
        serde_json::json!({
            "open": self.open,
            "height": self.height,
            "tab": self.tab.as_str(),
            "consoleLevel": self.console_level.as_str(),
            "networkFailedOnly": self.network_failed_only,
        })
    }
}

/// Spec 012: splitter fractions per layout shape (`grid:2x2:c`, `mixed`, …).
pub type SplitPrefs = BTreeMap<String, Vec<f32>>;
/// Layout shapes kept in the file (each ≤ 8 fractions, keys ≤ 64 bytes).
pub const MAX_SAVED_SPLITS: usize = 32;
const MAX_SPLIT_FRACTIONS: usize = 8;
const MAX_SPLIT_KEY: usize = 64;

/// A usable set of fractions: 1–8 finite positive numbers.
pub fn valid_split(key: &str, fractions: &[f32]) -> bool {
    !key.is_empty()
        && key.len() <= MAX_SPLIT_KEY
        && (1..=MAX_SPLIT_FRACTIONS).contains(&fractions.len())
        && fractions.iter().all(|f| f.is_finite() && *f > 0.0)
}

fn parse_splits(value: Value, warnings: &mut Vec<String>) -> SplitPrefs {
    let mut splits = SplitPrefs::new();
    let Value::Object(object) = value else {
        warnings.push(format!("unknown splits {value}; using defaults"));
        return splits;
    };
    let mut over = false;
    for (key, value) in object {
        let fractions: Option<Vec<f32>> = value
            .as_array()
            .and_then(|items| items.iter().map(|v| v.as_f64().map(|f| f as f32)).collect());
        match fractions {
            Some(f) if valid_split(&key, &f) => {
                if splits.len() >= MAX_SAVED_SPLITS {
                    over = true;
                } else {
                    splits.insert(key, f);
                }
            }
            _ => warnings.push(format!("unusable splits entry {key:?}; ignored")),
        }
    }
    if over {
        warnings.push(format!(
            "more than {MAX_SAVED_SPLITS} splits; extra ignored"
        ));
    }
    splits
}

/// Spec 053 (H08): key of the handoff notification switch in `desktop.json`.
pub const HANDOFF_NOTIFICATIONS: &str = "handoffNotifications";

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub theme: ThemePref,
    pub locale: LocalePref,
    /// Spec 013: monitor the window opens on; `Cursor` = window manager default.
    pub monitor: MonitorPref,
    /// Spec 012: workspace layout preferences.
    pub workspace: WorkspacePrefs,
    /// Spec 012 phase B: shared inspector.
    pub inspector: InspectorPrefs,
    /// Spec 012 phase B: splitter proportions per layout shape.
    pub splits: SplitPrefs,
    /// Spec 054: the agent activity glow.
    pub agent_glow: crate::agent_glow_model::GlowConfig,
    /// Spec 053 (H08): a system notification when a handoff arrives unfocused
    /// (`"handoffNotifications": false` turns it off; omitted while on).
    pub handoff_notifications: bool,
    /// Fields this version does not know, kept verbatim on save.
    extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings::new(ThemePref::default(), LocalePref::default())
    }
}

impl Settings {
    pub fn new(theme: ThemePref, locale: LocalePref) -> Self {
        Settings {
            theme,
            locale,
            monitor: MonitorPref::Cursor,
            workspace: WorkspacePrefs::default(),
            inspector: InspectorPrefs::default(),
            splits: SplitPrefs::new(),
            agent_glow: Default::default(),
            handoff_notifications: true,
            extra: Map::new(),
        }
    }

    /// Parses a v1 document. Unknown versions and non-objects are errors; a bad
    /// `theme`/`locale` value only resets that field and adds a warning.
    pub fn parse(bytes: &[u8]) -> Result<(Settings, Vec<String>), String> {
        let value: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid JSON: {e}"))?;
        let Value::Object(mut object) = value else {
            return Err("not a JSON object".into());
        };
        match object.remove("version") {
            Some(Value::Number(n)) if n.as_u64() == Some(VERSION) => {}
            Some(other) => return Err(format!("unsupported version {other}")),
            None => return Err("missing version".into()),
        }
        let mut warnings = Vec::new();
        let theme = match object.remove("theme") {
            None => ThemePref::default(),
            Some(Value::String(s)) if ThemePref::parse(&s).is_some() => {
                ThemePref::parse(&s).unwrap_or_default()
            }
            Some(other) => {
                warnings.push(format!("unknown theme {other}; using system"));
                ThemePref::default()
            }
        };
        let locale = match object.remove("locale") {
            None => LocalePref::default(),
            Some(Value::String(s)) if LocalePref::parse(&s).is_some() => {
                LocalePref::parse(&s).unwrap_or_default()
            }
            Some(other) => {
                warnings.push(format!("unknown locale {other}; using system"));
                LocalePref::default()
            }
        };
        let monitor = match object.remove("monitor") {
            None => MonitorPref::Cursor,
            Some(Value::String(s)) if MonitorPref::parse(&s).is_ok() => {
                MonitorPref::parse(&s).unwrap_or_default()
            }
            Some(other) => {
                warnings.push(format!("unknown monitor {other}; using the cursor monitor"));
                MonitorPref::Cursor
            }
        };
        let workspace = match object.remove("workspace") {
            None => WorkspacePrefs::default(),
            Some(value) => WorkspacePrefs::parse(value, &mut warnings),
        };
        let inspector = match object.remove("inspector") {
            None => InspectorPrefs::default(),
            Some(value) => InspectorPrefs::parse(value, &mut warnings),
        };
        let splits = match object.remove("splits") {
            None => SplitPrefs::new(),
            Some(value) => parse_splits(value, &mut warnings),
        };
        let agent_glow = match object.remove(crate::agent_glow_model::CONFIG_KEY) {
            None => Default::default(),
            Some(value) => crate::agent_glow_model::GlowConfig::parse(&value, &mut warnings),
        };
        let handoff_notifications = match object.remove(HANDOFF_NOTIFICATIONS) {
            None => true,
            Some(Value::Bool(on)) => on,
            Some(other) => {
                warnings.push(format!(
                    "unknown {HANDOFF_NOTIFICATIONS} {other}; using true"
                ));
                true
            }
        };
        Ok((
            Settings {
                theme,
                locale,
                monitor,
                workspace,
                inspector,
                splits,
                agent_glow,
                handoff_notifications,
                extra: object,
            },
            warnings,
        ))
    }

    pub fn to_json(&self) -> String {
        let mut object = Map::new();
        object.insert("version".into(), Value::from(VERSION));
        object.insert("theme".into(), Value::from(self.theme.as_str()));
        object.insert("locale".into(), Value::from(self.locale.as_str()));
        if self.monitor != MonitorPref::Cursor {
            object.insert("monitor".into(), Value::from(self.monitor.as_str()));
        }
        if self.workspace != WorkspacePrefs::default() {
            object.insert("workspace".into(), self.workspace.to_json());
        }
        if self.inspector != InspectorPrefs::default() {
            object.insert("inspector".into(), self.inspector.to_json());
        }
        if !self.splits.is_empty() {
            let splits: Map<String, Value> = self
                .splits
                .iter()
                .filter(|(k, f)| valid_split(k, f))
                .map(|(k, f)| {
                    // Round so the file stays readable and stable across saves.
                    let f: Vec<Value> = f
                        .iter()
                        .map(|v| Value::from(((*v as f64) * 10_000.0).round() / 10_000.0))
                        .collect();
                    (k.clone(), Value::from(f))
                })
                .collect();
            object.insert("splits".into(), Value::Object(splits));
        }
        if self.agent_glow != crate::agent_glow_model::GlowConfig::default() {
            object.insert(
                crate::agent_glow_model::CONFIG_KEY.into(),
                self.agent_glow.to_json(),
            );
        }
        if !self.handoff_notifications {
            object.insert(HANDOFF_NOTIFICATIONS.into(), Value::from(false));
        }
        for (key, value) in &self.extra {
            object.entry(key.clone()).or_insert_with(|| value.clone());
        }
        let mut text = serde_json::to_string_pretty(&Value::Object(object))
            .unwrap_or_else(|_| String::from("{}"));
        text.push('\n');
        text
    }
}

/// How the file looked when it was loaded.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadState {
    /// No file yet: defaults, created on the first save.
    Missing,
    Loaded,
    /// Present but unusable: defaults, moved aside before the next save.
    Invalid(String),
}

/// Preferences file location; `None` when no base directory is known.
pub fn config_path(get: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|v| !v.trim().is_empty());
    if let Some(dir) = non_empty("NAUTAZ_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join(FILE_NAME));
    }
    if let Some(xdg) = non_empty("XDG_CONFIG_HOME").map(PathBuf::from)
        && xdg.is_absolute()
    {
        return Some(xdg.join("nautaz").join(FILE_NAME));
    }
    if let Some(home) = non_empty("HOME") {
        return Some(PathBuf::from(home).join(".config/nautaz").join(FILE_NAME));
    }
    non_empty("APPDATA").map(|dir| PathBuf::from(dir).join("nautaz").join(FILE_NAME))
}

pub fn load(path: &Path) -> (Settings, LoadState, Vec<String>) {
    let bytes = match fs::metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return (Settings::default(), LoadState::Missing, Vec::new());
        }
        Err(e) => return invalid(format!("cannot stat: {e}")),
        Ok(meta) if !meta.is_file() => return invalid("not a regular file".into()),
        Ok(meta) if meta.len() > MAX_BYTES => {
            return invalid(format!("larger than {MAX_BYTES} bytes"));
        }
        Ok(_) => match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) => return invalid(format!("cannot read: {e}")),
        },
    };
    match Settings::parse(&bytes) {
        Ok((settings, warnings)) => (settings, LoadState::Loaded, warnings),
        Err(reason) => invalid(reason),
    }
}

fn invalid(reason: String) -> (Settings, LoadState, Vec<String>) {
    (
        Settings::default(),
        LoadState::Invalid(reason.clone()),
        vec![format!(
            "ignoring preferences file: {reason}; using defaults"
        )],
    )
}

/// Path the unusable file is moved to before a save replaces it.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

/// Atomically writes `settings` to `path` (0600 file, 0700 directory).
pub fn save(path: &Path, settings: &Settings) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no parent directory"))?;
    create_private_dir(dir)?;
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{file_name}.{}.tmp", std::process::id()));
    let result = write_new_private(&tmp, settings.to_json().as_bytes())
        .and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    sync_dir(dir);
    Ok(())
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

fn write_new_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // A stale temp file from a crashed run of this same PID is ours to replace.
    let _ = fs::remove_file(path);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = fs::File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// `NAUTAZ_THEME=light|dark` forces the frame theme; other values are ignored.
pub fn forced_theme(value: Option<&str>) -> Option<ThemePref> {
    match value?.trim() {
        "light" => Some(ThemePref::Light),
        "dark" => Some(ThemePref::Dark),
        _ => None,
    }
}

/// Theme precedence: `NAUTAZ_THEME` > saved choice (which may be `system`).
pub fn effective_theme(forced: Option<ThemePref>, saved: ThemePref) -> ThemePref {
    forced.unwrap_or(saved)
}

/// Locale precedence: saved explicit choice > system language.
pub fn effective_locale(saved: LocalePref, system: Locale) -> Locale {
    match saved {
        LocalePref::Es => Locale::Es,
        LocalePref::En => Locale::En,
        LocalePref::System => system,
    }
}

/// Runtime preferences of the desktop window: resolved values plus persistence.
#[derive(Debug)]
pub struct Prefs {
    settings: Settings,
    path: Option<PathBuf>,
    state: LoadState,
    forced_theme: Option<ThemePref>,
    system_locale: Locale,
    /// Spec 016: saves go to this writer thread (the window's UI thread never waits for
    /// the disk; `sync_all` took up to ~0.4 s). `None` = synchronous saves.
    writer: Option<Writer>,
    /// Spec 054: the file as last seen on disk (modification time, length) and when this
    /// process last saved it (its own write is not an outside edit).
    seen: Option<(std::time::SystemTime, u64)>,
    persisted_at: Option<std::time::Instant>,
}

#[derive(Debug)]
struct Writer {
    tx: Option<std::sync::mpsc::Sender<(PathBuf, Settings)>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Prefs {
    /// Reads the environment through `get` and the preferences file. Never fails.
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Prefs {
        let forced_theme = forced_theme(get("NAUTAZ_THEME").as_deref());
        let system_locale = i18n::system_locale(&get);
        let path = config_path(&get);
        let (settings, state) = match &path {
            Some(path) => {
                let (settings, state, warnings) = load(path);
                for warning in warnings {
                    warn(&format!("{}: {warning}", path.display()));
                }
                (settings, state)
            }
            None => {
                warn("no HOME/XDG_CONFIG_HOME: preferences are not persisted");
                (Settings::default(), LoadState::Missing)
            }
        };
        Prefs {
            settings,
            path,
            state,
            forced_theme,
            system_locale,
            writer: None,
            seen: None,
            persisted_at: None,
        }
        .with_seen()
    }

    fn file_stamp(&self) -> Option<(std::time::SystemTime, u64)> {
        let meta = fs::metadata(self.path.as_ref()?).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    fn with_seen(mut self) -> Prefs {
        self.seen = self.file_stamp();
        self
    }

    /// Spec 054: when the file changed on disk since it was last seen (an edit made outside
    /// the window), re-reads its `agent_activity_glow` object and applies it. Returns the
    /// warnings of that object (`Some(vec![])` = applied cleanly), or `None` when nothing
    /// changed. The rest of the file is not reloaded. A file that does not parse keeps the
    /// current glow and returns the reason.
    pub fn reload_agent_glow(&mut self) -> Option<Vec<String>> {
        let stamp = self.file_stamp();
        if stamp.is_none() || stamp == self.seen {
            return None;
        }
        self.seen = stamp;
        // This process's own save lands a moment after `persist`; it is not an edit.
        if self
            .persisted_at
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1500))
        {
            return None;
        }
        let bytes = fs::read(self.path.as_ref()?).ok()?;
        match Settings::parse(&bytes) {
            Ok((settings, warnings)) => {
                let key = crate::agent_glow_model::CONFIG_KEY;
                let warnings: Vec<String> =
                    warnings.into_iter().filter(|w| w.contains(key)).collect();
                if settings.agent_glow == self.settings.agent_glow && warnings.is_empty() {
                    return None;
                }
                self.settings.agent_glow = settings.agent_glow;
                Some(warnings)
            }
            Err(reason) => Some(vec![format!(
                "cannot re-read the preferences file ({reason}); keeping the current glow"
            )]),
        }
    }

    /// Spec 054: the agent activity glow (Settings rows, `ui.glow`).
    pub fn set_agent_glow(&mut self, glow: crate::agent_glow_model::GlowConfig) -> io::Result<()> {
        if self.settings.agent_glow == glow && self.state == LoadState::Loaded {
            return Ok(());
        }
        self.settings.agent_glow = glow;
        self.persist()
    }

    /// Spec 016: from now on saves run on a writer thread that keeps only the latest
    /// settings; dropping the `Prefs` flushes it. Write errors are logged to stderr.
    pub fn write_in_background(mut self) -> Prefs {
        let (tx, rx) = std::sync::mpsc::channel::<(PathBuf, Settings)>();
        let thread = std::thread::Builder::new()
            .name("nautaz-prefs".into())
            .spawn(move || {
                while let Ok(mut latest) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        latest = newer;
                    }
                    if let Err(e) = save(&latest.0, &latest.1) {
                        warn(&format!("cannot save preferences: {e}"));
                    }
                }
            });
        match thread {
            Ok(thread) => {
                self.writer = Some(Writer {
                    tx: Some(tx),
                    thread: Some(thread),
                });
            }
            Err(e) => warn(&format!("preferences are saved synchronously: {e}")),
        }
        self
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
    pub fn load_state(&self) -> &LoadState {
        &self.state
    }
    pub fn theme(&self) -> ThemePref {
        effective_theme(self.forced_theme, self.settings.theme)
    }
    pub fn theme_forced(&self) -> bool {
        self.forced_theme.is_some()
    }
    /// Language detected from the environment at startup.
    pub fn system_locale(&self) -> Locale {
        self.system_locale
    }
    pub fn locale(&self) -> Locale {
        effective_locale(self.settings.locale, self.system_locale)
    }

    /// Saves the choice. While `NAUTAZ_THEME` forces the theme the saved value
    /// changes but the effective theme stays forced.
    pub fn set_theme(&mut self, theme: ThemePref) -> io::Result<()> {
        if self.settings.theme == theme && self.state == LoadState::Loaded {
            return Ok(());
        }
        self.settings.theme = theme;
        self.persist()
    }

    pub fn set_locale(&mut self, locale: LocalePref) -> io::Result<()> {
        if self.settings.locale == locale && self.state == LoadState::Loaded {
            return Ok(());
        }
        self.settings.locale = locale;
        self.persist()
    }

    /// Spec 013: saved monitor; applies on the next launch (flag/env still win).
    pub fn set_monitor(&mut self, monitor: MonitorPref) -> io::Result<()> {
        if self.settings.monitor == monitor && self.state == LoadState::Loaded {
            return Ok(());
        }
        self.settings.monitor = monitor;
        self.persist()
    }

    /// Spec 012: workspace distribution and space list (collapsed, width).
    pub fn set_workspace(&mut self, workspace: WorkspacePrefs) -> io::Result<()> {
        if self.settings.workspace == workspace && self.state == LoadState::Loaded {
            return Ok(());
        }
        self.settings.workspace = workspace;
        self.persist()
    }

    /// Spec 012 phase B: inspector visibility, height, tab and filters.
    pub fn set_inspector(&mut self, inspector: InspectorPrefs) -> io::Result<()> {
        if self.settings.inspector == inspector && self.state == LoadState::Loaded {
            return Ok(());
        }
        self.settings.inspector = inspector;
        self.persist()
    }

    /// Spec 053 (H08): the handoff notification switch.
    pub fn set_handoff_notifications(&mut self, on: bool) -> io::Result<()> {
        if self.settings.handoff_notifications == on && self.state == LoadState::Loaded {
            return Ok(());
        }
        self.settings.handoff_notifications = on;
        self.persist()
    }

    /// Spec 012 phase B: splitter proportions (saved when a drag or key move ends).
    pub fn set_splits(&mut self, splits: SplitPrefs) -> io::Result<()> {
        if self.settings.splits == splits && self.state == LoadState::Loaded {
            return Ok(());
        }
        self.settings.splits = splits;
        self.persist()
    }

    fn persist(&mut self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let LoadState::Invalid(reason) = &self.state
            && path.exists()
        {
            let backup = backup_path(path);
            fs::rename(path, &backup)?;
            warn(&format!(
                "{}: moved unusable preferences ({reason}) to {}",
                path.display(),
                backup.display()
            ));
        }
        match self.writer.as_ref().and_then(|w| w.tx.as_ref()) {
            Some(tx) => {
                let _ = tx.send((path.clone(), self.settings.clone()));
            }
            None => save(path, &self.settings)?,
        }
        self.state = LoadState::Loaded;
        self.persisted_at = Some(std::time::Instant::now());
        Ok(())
    }
}

impl Drop for Writer {
    /// Flushes the pending save before the window exits.
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn warn(message: &str) {
    // stdout is reserved for protocol JSON; logs go to stderr.
    eprintln!("nautaz desktop: warning: {message}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::HashMap,
        sync::atomic::{AtomicU32, Ordering},
    };

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "nautaz-desktop-settings-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn s016_background_writes_keep_the_latest_settings_and_flush_on_drop() {
        let dir = TempDir::new();
        let config = dir.0.join("cfg");
        let get = env(&[("NAUTAZ_CONFIG_DIR", config.to_str().unwrap())]);
        let mut prefs = Prefs::load(&get).write_in_background();
        let started = std::time::Instant::now();
        for _ in 0..20 {
            prefs.set_theme(ThemePref::Dark).unwrap();
            prefs.set_theme(ThemePref::Light).unwrap();
        }
        prefs.set_theme(ThemePref::Dark).unwrap();
        // The caller never waits for 41 fsyncs.
        assert!(started.elapsed() < std::time::Duration::from_millis(50));
        drop(prefs);
        let reloaded = Prefs::load(&get);
        assert_eq!(reloaded.settings().theme, ThemePref::Dark);
        assert_eq!(reloaded.load_state(), &LoadState::Loaded);
    }

    #[test]
    fn config_path_precedence() {
        let p = |pairs: &[(&str, &str)]| config_path(env(pairs));
        assert_eq!(
            p(&[
                ("NAUTAZ_CONFIG_DIR", "/t/cfg"),
                ("XDG_CONFIG_HOME", "/x"),
                ("HOME", "/h")
            ]),
            Some(PathBuf::from("/t/cfg/desktop.json"))
        );
        assert_eq!(
            p(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]),
            Some(PathBuf::from("/x/nautaz/desktop.json"))
        );
        // The XDG spec says relative XDG_CONFIG_HOME values must be ignored.
        assert_eq!(
            p(&[("XDG_CONFIG_HOME", "rel"), ("HOME", "/h")]),
            Some(PathBuf::from("/h/.config/nautaz/desktop.json"))
        );
        assert_eq!(
            p(&[("XDG_CONFIG_HOME", ""), ("HOME", "/h")]),
            Some(PathBuf::from("/h/.config/nautaz/desktop.json"))
        );
        assert_eq!(p(&[]), None);
    }

    #[test]
    fn round_trip_through_the_file() {
        let tmp = TempDir::new();
        let path = tmp.0.join("nautaz").join(FILE_NAME);
        let settings = Settings::new(ThemePref::Dark, LocalePref::En);
        save(&path, &settings).unwrap();
        let (loaded, state, warnings) = load(&path);
        assert_eq!(state, LoadState::Loaded);
        assert!(warnings.is_empty());
        assert_eq!(loaded, settings);
        let text = fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"version":1,"theme":"dark","locale":"en"})
        );
        // No temp file is left behind.
        let names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from(FILE_NAME)]);
    }

    #[cfg(unix)]
    #[test]
    fn file_is_0600_and_directory_0700() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new();
        let dir = tmp.0.join("nautaz");
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let path = dir.join(FILE_NAME);
        save(&path, &Settings::default()).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    fn missing_file_is_defaults_without_warning() {
        let tmp = TempDir::new();
        let (settings, state, warnings) = load(&tmp.0.join(FILE_NAME));
        assert_eq!(settings, Settings::default());
        assert_eq!(state, LoadState::Missing);
        assert!(warnings.is_empty());
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults_with_warning() {
        let tmp = TempDir::new();
        let path = tmp.0.join(FILE_NAME);
        for garbage in [&b"{not json"[..], b"[1,2]", b"\"dark\"", b"", b"\xff\xfe"] {
            fs::write(&path, garbage).unwrap();
            let (settings, state, warnings) = load(&path);
            assert_eq!(settings, Settings::default());
            assert!(matches!(state, LoadState::Invalid(_)), "{garbage:?}");
            assert_eq!(warnings.len(), 1);
        }
    }

    #[test]
    fn oversized_or_non_regular_file_is_invalid() {
        let tmp = TempDir::new();
        let path = tmp.0.join(FILE_NAME);
        fs::write(&path, vec![b' '; (MAX_BYTES + 1) as usize]).unwrap();
        assert!(matches!(load(&path).1, LoadState::Invalid(_)));
        let dir_path = tmp.0.join("as-dir");
        fs::create_dir_all(&dir_path).unwrap();
        assert!(matches!(load(&dir_path).1, LoadState::Invalid(_)));
    }

    #[test]
    fn unknown_or_missing_version_is_invalid() {
        for doc in [
            r#"{"version":2,"theme":"dark","locale":"en"}"#,
            r#"{"version":"1","theme":"dark"}"#,
            r#"{"theme":"dark"}"#,
        ] {
            assert!(Settings::parse(doc.as_bytes()).is_err(), "{doc}");
        }
    }

    #[test]
    fn unknown_fields_are_preserved_and_bad_values_reset_per_field() {
        let doc = br#"{"version":1,"theme":"blue","locale":"en","future":{"a":1}}"#;
        let (settings, warnings) = Settings::parse(doc).unwrap();
        assert_eq!(settings.theme, ThemePref::System);
        assert_eq!(settings.locale, LocalePref::En);
        assert_eq!(warnings.len(), 1);
        let value: Value = serde_json::from_str(&settings.to_json()).unwrap();
        assert_eq!(value["future"], serde_json::json!({"a":1}));
        assert_eq!(value["version"], 1);
        assert_eq!(value["theme"], "system");
    }

    #[test]
    fn saving_after_a_corrupt_load_keeps_a_backup() {
        let tmp = TempDir::new();
        let path = tmp.0.join(FILE_NAME);
        fs::write(&path, b"{garbage").unwrap();
        let dir = tmp.0.to_string_lossy().into_owned();
        let mut prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir)]));
        assert!(matches!(prefs.load_state(), LoadState::Invalid(_)));
        // Loading alone never touches the file.
        assert_eq!(fs::read(&path).unwrap(), b"{garbage");
        prefs.set_theme(ThemePref::Light).unwrap();
        assert_eq!(fs::read(backup_path(&path)).unwrap(), b"{garbage");
        let (settings, state, _) = load(&path);
        assert_eq!(state, LoadState::Loaded);
        assert_eq!(settings.theme, ThemePref::Light);
    }

    #[test]
    fn env_force_beats_saved_theme_which_beats_system() {
        assert_eq!(forced_theme(Some("dark")), Some(ThemePref::Dark));
        assert_eq!(forced_theme(Some("light")), Some(ThemePref::Light));
        assert_eq!(forced_theme(Some("system")), None);
        assert_eq!(forced_theme(Some("blue")), None);
        assert_eq!(forced_theme(None), None);
        assert_eq!(
            effective_theme(Some(ThemePref::Light), ThemePref::Dark),
            ThemePref::Light
        );
        assert_eq!(effective_theme(None, ThemePref::Dark), ThemePref::Dark);
        assert_eq!(effective_theme(None, ThemePref::System), ThemePref::System);
    }

    #[test]
    fn saved_locale_beats_system_locale() {
        assert_eq!(effective_locale(LocalePref::En, Locale::Es), Locale::En);
        assert_eq!(effective_locale(LocalePref::Es, Locale::En), Locale::Es);
        assert_eq!(effective_locale(LocalePref::System, Locale::En), Locale::En);
    }

    #[test]
    fn prefs_resolve_precedence_and_persist_choices() {
        let tmp = TempDir::new();
        let dir = tmp.0.to_string_lossy().into_owned();
        let mut prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir), ("LANG", "es_ES.UTF-8")]));
        assert_eq!(prefs.theme(), ThemePref::System);
        assert_eq!(prefs.locale(), Locale::Es);
        prefs.set_locale(LocalePref::En).unwrap();
        prefs.set_theme(ThemePref::Dark).unwrap();

        // Next launch with a Spanish system: the saved choice wins.
        let prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir), ("LANG", "es_ES.UTF-8")]));
        assert_eq!(prefs.locale(), Locale::En);
        assert_eq!(prefs.theme(), ThemePref::Dark);
        assert!(!prefs.theme_forced());

        // NAUTAZ_THEME still forces the theme over the saved choice.
        let mut prefs = Prefs::load(env(&[
            ("NAUTAZ_CONFIG_DIR", &dir),
            ("NAUTAZ_THEME", "light"),
        ]));
        assert_eq!(prefs.theme(), ThemePref::Light);
        assert!(prefs.theme_forced());
        prefs.set_theme(ThemePref::System).unwrap();
        assert_eq!(prefs.theme(), ThemePref::Light);
        assert_eq!(prefs.settings().theme, ThemePref::System);
    }

    #[test]
    fn language_selector_offers_system_es_en_in_that_order() {
        assert_eq!(
            LocalePref::OPTIONS,
            [LocalePref::System, LocalePref::Es, LocalePref::En]
        );
        assert_eq!(LocalePref::System.short_label(Locale::Es), "Auto");
        assert_eq!(LocalePref::System.short_label(Locale::En), "Auto");
        assert_eq!(LocalePref::Es.short_label(Locale::En), "ES");
        assert_eq!(LocalePref::En.short_label(Locale::Es), "EN");
    }

    #[test]
    fn system_choice_tooltip_names_the_detected_language() {
        assert_eq!(
            LocalePref::System.tooltip(Locale::Es, Locale::Es),
            "Idioma de la interfaz: Sistema (español)"
        );
        assert_eq!(
            LocalePref::System.tooltip(Locale::Es, Locale::En),
            "Idioma de la interfaz: Sistema (inglés)"
        );
        assert_eq!(
            LocalePref::System.tooltip(Locale::En, Locale::En),
            "Interface language: System (English)"
        );
        assert_eq!(
            LocalePref::System.tooltip(Locale::En, Locale::Es),
            "Interface language: System (Spanish)"
        );
        assert_eq!(
            LocalePref::Es.tooltip(Locale::En, Locale::En),
            "Interface language: Spanish"
        );
        assert_eq!(
            LocalePref::En.tooltip(Locale::Es, Locale::Es),
            "Idioma de la interfaz: Inglés"
        );
    }

    #[test]
    fn choosing_system_saves_it_and_resolves_the_detected_language() {
        let tmp = TempDir::new();
        let dir = tmp.0.to_string_lossy().into_owned();
        let launch = || Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir), ("LANG", "en_US.UTF-8")]));
        let mut prefs = launch();
        assert_eq!(prefs.system_locale(), Locale::En);
        prefs.set_locale(LocalePref::Es).unwrap();
        assert_eq!(prefs.locale(), Locale::Es);
        assert_eq!(prefs.settings().locale, LocalePref::Es);

        // Back to "follow the system": saved as `system`, UI turns English.
        prefs.set_locale(LocalePref::System).unwrap();
        assert_eq!(prefs.settings().locale, LocalePref::System);
        assert_eq!(prefs.locale(), Locale::En);
        let path = prefs.path().unwrap().to_path_buf();
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["locale"], "system");

        // It persists and keeps following the environment on the next launch.
        let prefs = launch();
        assert_eq!(prefs.settings().locale, LocalePref::System);
        assert_eq!(prefs.locale(), Locale::En);
        let prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir), ("LANG", "es_AR.UTF-8")]));
        assert_eq!(prefs.locale(), Locale::Es);
    }

    #[test]
    fn system_locale_round_trips_through_the_file() {
        let tmp = TempDir::new();
        let path = tmp.0.join(FILE_NAME);
        let settings = Settings::new(ThemePref::Light, LocalePref::System);
        save(&path, &settings).unwrap();
        let (loaded, state, warnings) = load(&path);
        assert_eq!(state, LoadState::Loaded);
        assert!(warnings.is_empty());
        assert_eq!(loaded, settings);
        for pref in LocalePref::OPTIONS {
            assert_eq!(LocalePref::parse(pref.as_str()), Some(pref));
        }
    }

    #[test]
    fn theme_control_cycles_system_light_dark() {
        let mut theme = ThemePref::System;
        let mut seen = Vec::new();
        for _ in 0..3 {
            theme = theme.next();
            seen.push(theme);
        }
        assert_eq!(seen, [ThemePref::Light, ThemePref::Dark, ThemePref::System]);
    }

    #[test]
    fn spec013_monitor_preference_round_trips_and_is_omitted_for_cursor() {
        let tmp = TempDir::new();
        let path = tmp.0.join(FILE_NAME);
        let mut settings = Settings::new(ThemePref::Dark, LocalePref::En);
        settings.monitor = MonitorPref::Named("HDMI-1-0".into());
        save(&path, &settings).unwrap();
        let (loaded, state, warnings) = load(&path);
        assert_eq!(state, LoadState::Loaded);
        assert!(warnings.is_empty());
        assert_eq!(loaded.monitor, MonitorPref::Named("HDMI-1-0".into()));
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["monitor"], "HDMI-1-0");
        // The default (cursor) is not written: pre-013 files stay byte-identical.
        let value: Value =
            serde_json::from_str(&Settings::new(ThemePref::Dark, LocalePref::En).to_json())
                .unwrap();
        assert_eq!(value.get("monitor"), None);
        let (primary, _) = Settings::parse(br#"{"version":1,"monitor":"primary"}"#).unwrap();
        assert_eq!(primary.monitor, MonitorPref::Primary);
    }

    #[test]
    fn spec013_bad_monitor_value_resets_only_that_field() {
        for doc in [
            &br#"{"version":1,"theme":"dark","monitor":"a b"}"#[..],
            br#"{"version":1,"theme":"dark","monitor":3}"#,
        ] {
            let (settings, warnings) = Settings::parse(doc).unwrap();
            assert_eq!(settings.monitor, MonitorPref::Cursor);
            assert_eq!(settings.theme, ThemePref::Dark);
            assert_eq!(warnings.len(), 1);
        }
    }

    #[test]
    fn spec013_prefs_persist_the_monitor_choice() {
        let tmp = TempDir::new();
        let dir = tmp.0.to_string_lossy().into_owned();
        let mut prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir)]));
        assert_eq!(prefs.settings().monitor, MonitorPref::Cursor);
        prefs
            .set_monitor(MonitorPref::Named("DP-1-0".into()))
            .unwrap();
        let prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir)]));
        assert_eq!(
            prefs.settings().monitor,
            MonitorPref::Named("DP-1-0".into())
        );
        let mut prefs = prefs;
        prefs.set_monitor(MonitorPref::Cursor).unwrap();
        let text = fs::read_to_string(prefs.path().unwrap()).unwrap();
        assert!(!text.contains("monitor"), "{text}");
    }

    #[test]
    fn spec012_workspace_prefs_round_trip_and_are_omitted_by_default() {
        let tmp = TempDir::new();
        let path = tmp.0.join(FILE_NAME);
        let mut settings = Settings::new(ThemePref::Light, LocalePref::Es);
        settings.workspace = WorkspacePrefs {
            distribution: DistributionPref::Mixed,
            sidebar_collapsed: true,
            sidebar_width: 240,
        };
        save(&path, &settings).unwrap();
        let (loaded, _, warnings) = load(&path);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(loaded.workspace, settings.workspace);
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["workspace"],
            serde_json::json!({"distribution":"mixed","sidebarCollapsed":true,"sidebarWidth":240})
        );
        // Defaults are not written: files from before spec 012 stay byte-identical.
        let default = Settings::new(ThemePref::Light, LocalePref::Es).to_json();
        assert!(!default.contains("workspace"), "{default}");
        assert_eq!(WorkspacePrefs::default().sidebar_width, 208);
    }

    #[test]
    fn spec012_bad_workspace_fields_reset_one_by_one_and_width_is_clamped() {
        let (settings, warnings) = Settings::parse(
            br#"{"version":1,"theme":"dark","workspace":{"distribution":"tiles","sidebarCollapsed":true,"sidebarWidth":9999}}"#,
        )
        .unwrap();
        assert_eq!(settings.theme, ThemePref::Dark);
        assert_eq!(settings.workspace.distribution, DistributionPref::Auto);
        assert!(settings.workspace.sidebar_collapsed);
        assert_eq!(settings.workspace.sidebar_width, 320);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let (settings, warnings) = Settings::parse(br#"{"version":1,"workspace":"wide"}"#).unwrap();
        assert_eq!(settings.workspace, WorkspacePrefs::default());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn spec012_prefs_persist_workspace_choices() {
        let tmp = TempDir::new();
        let dir = tmp.0.to_string_lossy().into_owned();
        let mut prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir)]));
        let mut workspace = prefs.settings().workspace;
        workspace.sidebar_collapsed = true;
        workspace.distribution = DistributionPref::Grid;
        prefs.set_workspace(workspace).unwrap();
        let prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir)]));
        assert_eq!(prefs.settings().workspace, workspace);
    }
    #[test]
    fn spec012_inspector_and_splits_round_trip_and_are_omitted_by_default() {
        let tmp = TempDir::new();
        let path = tmp.0.join(FILE_NAME);
        let mut settings = Settings::new(ThemePref::Dark, LocalePref::En);
        settings.inspector = InspectorPrefs {
            open: true,
            height: 300,
            tab: InspectorTab::Network,
            console_level: LevelFilter::Errors,
            network_failed_only: true,
        };
        settings
            .splits
            .insert("grid:2x2:c".into(), vec![0.25, 0.75]);
        save(&path, &settings).unwrap();
        let (loaded, _, warnings) = load(&path);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(loaded.inspector, settings.inspector);
        assert_eq!(loaded.splits, settings.splits);
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["inspector"],
            serde_json::json!({"open":true,"height":300,"tab":"network","consoleLevel":"errors","networkFailedOnly":true})
        );
        assert_eq!(
            value["splits"]["grid:2x2:c"],
            serde_json::json!([0.25, 0.75])
        );
        // Defaults are not written; the inspector starts closed (spec §10).
        let default = Settings::new(ThemePref::Light, LocalePref::Es).to_json();
        assert!(
            !default.contains("inspector") && !default.contains("splits"),
            "{default}"
        );
        assert!(!InspectorPrefs::default().open);
        assert_eq!(InspectorPrefs::default().height, 220);
        assert_eq!(InspectorPrefs::default().tab, InspectorTab::Console);
    }

    #[test]
    fn spec012_files_written_before_phase_b_load_with_safe_defaults() {
        let (settings, warnings) = Settings::parse(
            br#"{"version":1,"theme":"dark","locale":"en","workspace":{"distribution":"grid","sidebarCollapsed":false,"sidebarWidth":240}}"#,
        )
        .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(settings.workspace.distribution, DistributionPref::Grid);
        assert_eq!(settings.inspector, InspectorPrefs::default());
        assert!(settings.splits.is_empty());
    }

    #[test]
    fn spec012_bad_inspector_and_split_values_reset_one_by_one() {
        let (settings, warnings) = Settings::parse(
            br#"{"version":1,"inspector":{"open":"yes","height":99999,"tab":"elements","consoleLevel":"warnings","networkFailedOnly":1},
               "splits":{"grid:2x2:c":[0.5,0.5],"bad":[0,1],"nan":["x"],"empty":[],"huge":[1,1,1,1,1,1,1,1,1]}}"#,
        )
        .unwrap();
        assert!(!settings.inspector.open);
        assert_eq!(settings.inspector.height, 640);
        assert_eq!(settings.inspector.tab, InspectorTab::Console);
        assert_eq!(settings.inspector.console_level, LevelFilter::Warnings);
        assert!(!settings.inspector.network_failed_only);
        assert_eq!(settings.splits.len(), 1);
        assert_eq!(settings.splits["grid:2x2:c"], vec![0.5, 0.5]);
        assert_eq!(warnings.len(), 7, "{warnings:?}");
        let (settings, warnings) =
            Settings::parse(br#"{"version":1,"inspector":[],"splits":3}"#).unwrap();
        assert_eq!(settings.inspector, InspectorPrefs::default());
        assert!(settings.splits.is_empty());
        assert_eq!(warnings.len(), 2);
        assert_eq!(InspectorPrefs::clamp_height(10.0), 120);
    }

    #[test]
    fn spec012_split_map_is_bounded() {
        let mut splits = SplitPrefs::new();
        for i in 0..(MAX_SAVED_SPLITS + 10) {
            splits.insert(format!("grid:{i}x1:c"), vec![0.5, 0.5]);
        }
        let mut settings = Settings::new(ThemePref::Light, LocalePref::Es);
        settings.splits = splits;
        let (loaded, warnings) = Settings::parse(settings.to_json().as_bytes()).unwrap();
        assert_eq!(loaded.splits.len(), MAX_SAVED_SPLITS);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    #[test]
    fn s054_glow_round_trips_is_omitted_by_default_and_bad_values_reset() {
        use crate::agent_glow_model::GlowConfig;
        let dir = TempDir::new();
        let path = dir.0.join(FILE_NAME);
        let mut settings = Settings::new(ThemePref::Dark, LocalePref::En);
        let plain: Value = serde_json::from_str(&settings.to_json()).unwrap();
        assert!(plain.get("agent_activity_glow").is_none());
        let mut warnings = Vec::new();
        settings.agent_glow = GlowConfig::default().patched(
            &serde_json::json!({"glow": {"intensity": 0.5}, "colors": {"primary": "#102030"}}),
            &mut warnings,
        );
        save(&path, &settings).unwrap();
        let (loaded, state, warnings) = load(&path);
        assert_eq!(state, LoadState::Loaded);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(loaded.agent_glow, settings.agent_glow);
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["agent_activity_glow"]["glow"]["intensity"],
            serde_json::json!(0.5)
        );
        assert_eq!(value["agent_activity_glow"]["colors"]["primary"], "#102030");
        let (bad, warnings) = Settings::parse(
            br#"{"version":1,"theme":"dark","agent_activity_glow":{"glow":{"spread":9999}}}"#,
        )
        .unwrap();
        assert_eq!(bad.agent_glow, GlowConfig::default());
        assert_eq!(bad.theme, ThemePref::Dark);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    #[test]
    fn s054_an_outside_edit_of_the_glow_is_picked_up_and_own_saves_are_not() {
        let dir = TempDir::new();
        let path = dir.0.join(FILE_NAME);
        let dir_s = dir.0.to_string_lossy().into_owned();
        let mut prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir_s)]));
        assert_eq!(prefs.reload_agent_glow(), None);
        let mut glow = prefs.settings().agent_glow;
        glow.glow.spread = 150.0;
        prefs.set_agent_glow(glow).unwrap();
        // Our own save is not an outside edit.
        assert_eq!(prefs.reload_agent_glow(), None);
        prefs.persisted_at = None;
        let text = r#"{"version":1,"theme":"light","agent_activity_glow":{"enabled":false,"dot_matrix":{"opacity":3}}}"#;
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&path, text).unwrap();
        let warnings = prefs.reload_agent_glow().expect("changed on disk");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(!prefs.settings().agent_glow.enabled);
        assert_eq!(
            prefs.settings().agent_glow.glow.spread,
            crate::agent_glow_model::GlowConfig::default().glow.spread
        );
        // Only the glow reloads; the rest of the running preferences stay.
        assert_eq!(prefs.settings().theme, ThemePref::System);
        assert_eq!(prefs.reload_agent_glow(), None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&path, "{broken").unwrap();
        let warnings = prefs.reload_agent_glow().unwrap();
        assert!(warnings[0].contains("keeping the current glow"));
        assert!(!prefs.settings().agent_glow.enabled);
    }

    #[test]
    fn spec012_prefs_persist_inspector_and_splits() {
        let tmp = TempDir::new();
        let dir = tmp.0.to_string_lossy().into_owned();
        let mut prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir)]));
        let mut inspector = prefs.settings().inspector;
        inspector.open = true;
        inspector.tab = InspectorTab::Details;
        prefs.set_inspector(inspector).unwrap();
        let mut splits = prefs.settings().splits.clone();
        splits.insert("mixed".into(), vec![0.7, 0.3]);
        prefs.set_splits(splits.clone()).unwrap();
        let prefs = Prefs::load(env(&[("NAUTAZ_CONFIG_DIR", &dir)]));
        assert_eq!(prefs.settings().inspector, inspector);
        assert_eq!(prefs.settings().splits, splits);
    }

    #[test]
    fn spec053_handoff_notifications_default_on_saved_only_when_off() {
        let mut settings = Settings::default();
        assert!(settings.handoff_notifications);
        let plain: Value = serde_json::from_str(&settings.to_json()).unwrap();
        assert!(plain.get(HANDOFF_NOTIFICATIONS).is_none());
        settings.handoff_notifications = false;
        let (loaded, warnings) = Settings::parse(settings.to_json().as_bytes()).unwrap();
        assert!(!loaded.handoff_notifications && warnings.is_empty());
        let (bad, warnings) =
            Settings::parse(br#"{"version":1,"handoffNotifications":"no"}"#).unwrap();
        assert!(bad.handoff_notifications);
        assert_eq!(warnings.len(), 1);
    }
}
