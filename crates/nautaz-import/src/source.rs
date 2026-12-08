//! Browser sources (reusable by every import store): where each Chromium-based browser
//! keeps its user data dir on Linux, which profiles it has (`Local State`), which one was
//! last used, the system default browser and a private copy of a locked store file.

use nautaz_protocol::{BrowserKind, CommandError};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// User-visible product name.
pub fn display_name(browser: BrowserKind) -> &'static str {
    match browser {
        BrowserKind::Chrome => "Google Chrome",
        BrowserKind::Brave => "Brave",
        BrowserKind::Chromium => "Chromium",
        BrowserKind::Edge => "Microsoft Edge",
        BrowserKind::Vivaldi => "Vivaldi",
    }
}

/// User data dir relative to `$XDG_CONFIG_HOME` (Linux stable channels).
pub fn config_subdir(browser: BrowserKind) -> &'static str {
    match browser {
        BrowserKind::Chrome => "google-chrome",
        BrowserKind::Brave => "BraveSoftware/Brave-Browser",
        BrowserKind::Chromium => "chromium",
        BrowserKind::Edge => "microsoft-edge",
        BrowserKind::Vivaldi => "vivaldi",
    }
}

/// `$XDG_CONFIG_HOME` (absolute) or `~/.config` (the Linux browsers' home).
pub fn config_home(get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    crate::platform::browsers_home(crate::platform::Platform::Linux, get)
}

/// The browser of a `.desktop` id (`xdg-settings get default-web-browser`).
pub fn browser_for_desktop_id(id: &str) -> Option<BrowserKind> {
    let id = id.trim().to_ascii_lowercase();
    let id = id.strip_suffix(".desktop").unwrap_or(&id);
    if id.starts_with("google-chrome") || id == "com.google.chrome" {
        Some(BrowserKind::Chrome)
    } else if id.starts_with("brave") || id == "com.brave.browser" {
        Some(BrowserKind::Brave)
    } else if id.starts_with("chromium") || id == "org.chromium.chromium" {
        Some(BrowserKind::Chromium)
    } else if id.starts_with("microsoft-edge") || id == "com.microsoft.edge" {
        Some(BrowserKind::Edge)
    } else if id.starts_with("vivaldi") || id == "com.vivaldi.vivaldi" {
        Some(BrowserKind::Vivaldi)
    } else {
        None
    }
}

/// Best guess of the browser that owns a user data dir (keyring entry), on any layout.
pub fn infer_browser_from_dir(dir: &Path) -> Option<BrowserKind> {
    crate::platform::infer_browser(&dir.to_string_lossy())
}

/// `xdg-settings get default-web-browser` (bounded to 2 s); `None` when unavailable (and
/// always outside Linux: the system default is not read there).
pub fn system_default_desktop_id() -> Option<String> {
    use std::process::{Command, Stdio};
    if !cfg!(target_os = "linux") {
        return None;
    }
    let mut child = Command::new("xdg-settings")
        .args(["get", "default-web-browser"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if started.elapsed() > std::time::Duration::from_secs(2) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
    let id = out.trim().to_string();
    (!id.is_empty()).then_some(id)
}

/// One profile directory of a user data dir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileEntry {
    /// Directory name (`Default`, `Profile 1`…), the id used by `from.profile`.
    pub dir: String,
    /// Display name from `Local State` (`profile.info_cache.<dir>.name`).
    pub name: Option<String>,
}

/// A user data dir and its profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub browser: Option<BrowserKind>,
    pub user_data_dir: PathBuf,
    pub profiles: Vec<ProfileEntry>,
    /// `Local State` `profile.last_used`, when it names an existing profile.
    pub last_used: Option<String>,
}
impl Installation {
    pub fn has_profile(&self, dir: &str) -> bool {
        self.profiles.iter().any(|profile| profile.dir == dir)
    }
    /// The profile used when none is named: last used > `Default` > the only profile.
    pub fn default_profile(&self) -> Option<String> {
        if let Some(last) = &self.last_used {
            return Some(last.clone());
        }
        if self.has_profile("Default") {
            return Some("Default".into());
        }
        match self.profiles.as_slice() {
            [only] => Some(only.dir.clone()),
            _ => None,
        }
    }
    pub fn profile_dirs(&self) -> Vec<String> {
        self.profiles
            .iter()
            .map(|profile| profile.dir.clone())
            .collect()
    }
}

/// A directory is a profile when it holds a cookie store, preferences or (spec 040) a
/// web storage store.
fn looks_like_profile(dir: &Path) -> bool {
    dir.is_dir()
        && (dir.join("Cookies").is_file()
            || dir.join("Network").join("Cookies").is_file()
            || dir.join("Preferences").is_file()
            || dir.join("Local Storage").join("leveldb").is_dir()
            || dir.join("Session Storage").is_dir())
}

/// Read a user data dir (`None` when it does not exist).
pub fn read_installation(
    user_data_dir: &Path,
    browser: Option<BrowserKind>,
) -> Option<Installation> {
    if !user_data_dir.is_dir() {
        return None;
    }
    let state: Value = std::fs::read(user_data_dir.join("Local State"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    let mut profiles: Vec<ProfileEntry> = Vec::new();
    if let Some(cache) = state["profile"]["info_cache"].as_object() {
        for (dir, info) in cache {
            if nautaz_protocol::validate_profile_name(dir).is_ok()
                && looks_like_profile(&user_data_dir.join(dir))
            {
                profiles.push(ProfileEntry {
                    dir: dir.clone(),
                    name: info["name"].as_str().map(str::to_string),
                });
            }
        }
    }
    // Profiles missing from `Local State` (a copied dir, a fresh `Default`).
    if let Ok(entries) = std::fs::read_dir(user_data_dir) {
        let mut extra: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name == "Default" || name.starts_with("Profile "))
            .filter(|name| !profiles.iter().any(|p| &p.dir == name))
            .filter(|name| looks_like_profile(&user_data_dir.join(name)))
            .collect();
        extra.sort();
        profiles.extend(
            extra
                .into_iter()
                .map(|dir| ProfileEntry { dir, name: None }),
        );
    }
    profiles.sort_by_key(|a| profile_order(&a.dir));
    let last_used = state["profile"]["last_used"]
        .as_str()
        .filter(|last| profiles.iter().any(|p| &p.dir == last))
        .map(str::to_string);
    Some(Installation {
        browser,
        user_data_dir: user_data_dir.to_path_buf(),
        profiles,
        last_used,
    })
}

/// `Default` first, then `Profile N` numerically, then the rest by name.
fn profile_order(dir: &str) -> (u8, u64, String) {
    if dir == "Default" {
        return (0, 0, String::new());
    }
    match dir
        .strip_prefix("Profile ")
        .and_then(|n| n.parse::<u64>().ok())
    {
        Some(number) => (1, number, String::new()),
        None => (2, 0, dir.to_string()),
    }
}

/// Where browsers are looked up (real filesystem, or a fake in tests).
pub trait Catalog {
    fn installation(&self, browser: BrowserKind) -> Option<Installation>;
    fn installation_at(&self, user_data_dir: &Path) -> Option<Installation>;
    /// The system default browser, when it is a supported one.
    fn system_default(&self) -> Option<BrowserKind>;
}

/// The real user's browsers: `$XDG_CONFIG_HOME` (Linux), `~/Library/Application Support`
/// (macOS) or `%LOCALAPPDATA%` (Windows).
pub struct SystemCatalog {
    platform: Option<crate::platform::Platform>,
    env: std::collections::HashMap<&'static str, String>,
    /// The system default browser, asked to `xdg-settings` only when auto-detection needs it.
    system_default: std::sync::OnceLock<Option<BrowserKind>>,
}
impl SystemCatalog {
    pub fn from_env(get: &dyn Fn(&str) -> Option<String>) -> Self {
        Self::for_platform(crate::platform::Platform::current(), get)
    }
    /// Spec 042-C: the catalog of another platform's layout (tests).
    pub fn for_platform(
        platform: Option<crate::platform::Platform>,
        get: &dyn Fn(&str) -> Option<String>,
    ) -> Self {
        let env = ["XDG_CONFIG_HOME", "HOME", "LOCALAPPDATA"]
            .into_iter()
            .filter_map(|name| get(name).map(|value| (name, value)))
            .collect();
        Self {
            platform,
            env,
            system_default: std::sync::OnceLock::new(),
        }
    }
    pub fn process() -> Self {
        Self::from_env(&|name| std::env::var(name).ok())
    }
}
impl Catalog for SystemCatalog {
    fn installation(&self, browser: BrowserKind) -> Option<Installation> {
        let get = |name: &str| self.env.get(name).cloned();
        let dir = crate::platform::user_data_dir(self.platform?, browser, &get)?;
        read_installation(&dir, Some(browser))
    }
    fn installation_at(&self, user_data_dir: &Path) -> Option<Installation> {
        read_installation(user_data_dir, infer_browser_from_dir(user_data_dir))
    }
    fn system_default(&self) -> Option<BrowserKind> {
        *self
            .system_default
            .get_or_init(|| system_default_desktop_id().and_then(|id| browser_for_desktop_id(&id)))
    }
}

/// The cookie store of a profile: `Network/Cookies` (newer layout) or `Cookies`,
/// whichever was written last when both exist.
pub fn cookie_db(profile_dir: &Path) -> Option<PathBuf> {
    let candidates = [
        profile_dir.join("Network").join("Cookies"),
        profile_dir.join("Cookies"),
    ];
    candidates
        .into_iter()
        .filter(|path| path.is_file())
        .max_by_key(|path| std::fs::metadata(path).and_then(|m| m.modified()).ok())
}

/// A private (0700) temporary copy of a SQLite store and its `-wal`/`-journal`, so a
/// running browser never blocks the read. Removed on drop.
pub struct PrivateCopy {
    dir: PathBuf,
    db: PathBuf,
}
impl PrivateCopy {
    pub fn of(db: &Path) -> Result<Self, CommandError> {
        let unreadable = |error: std::io::Error| {
            CommandError::new(
                "COOKIE_DB_UNREADABLE",
                format!("cannot copy the browser store: {}", error.kind()),
            )
        };
        let dir = private_temp_dir().map_err(unreadable)?;
        let copy = Self {
            db: dir.join("store.sqlite"),
            dir,
        };
        copy_private(db, &copy.db).map_err(unreadable)?;
        for suffix in ["-wal", "-journal"] {
            let side = PathBuf::from(format!("{}{suffix}", db.display()));
            if side.is_file() {
                let target = PathBuf::from(format!("{}{suffix}", copy.db.display()));
                copy_private(&side, &target).map_err(unreadable)?;
            }
        }
        Ok(copy)
    }
    pub fn path(&self) -> &Path {
        &self.db
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}
impl Drop for PrivateCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Spec 040: a private (0700) temporary copy of a store directory (LevelDB), without the
/// files named in `skip` (`LOCK`: the running browser holds it). Files are copied 0600,
/// subdirectories ignored (LevelDB stores are flat). Removed on drop.
pub struct PrivateDirCopy {
    dir: PathBuf,
}
impl PrivateDirCopy {
    pub fn of(source: &Path, skip: &[&str]) -> std::io::Result<Self> {
        let copy = Self {
            dir: private_temp_dir()?,
        };
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            let name = entry.file_name();
            if skip.iter().any(|skipped| name == *skipped) || !entry.file_type()?.is_file() {
                continue;
            }
            copy_private(&entry.path(), &copy.dir.join(&name))?;
        }
        Ok(copy)
    }
    pub fn path(&self) -> &Path {
        &self.dir
    }
}
impl Drop for PrivateDirCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn private_temp_dir() -> std::io::Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir();
    for _ in 0..16 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!(
            "nautaz-import-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let dir = base.join(name);
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other("no free temporary directory name"))
}

fn copy_private(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut target = options.open(to)?;
    std::io::copy(&mut source, &mut target)?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::{Path, PathBuf};

    /// A unique temporary directory removed on drop.
    pub struct TempDir(pub PathBuf);
    impl TempDir {
        pub fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static N: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "nautaz-import-test-{tag}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A user data dir with `Local State` and the given profiles (each with `Preferences`).
    pub fn user_data_dir(root: &Path, profiles: &[(&str, &str)], last_used: Option<&str>) {
        let mut cache = serde_json::Map::new();
        for (dir, name) in profiles {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("Preferences"), "{}").unwrap();
            cache.insert(dir.to_string(), serde_json::json!({"name": name}));
        }
        let mut profile = serde_json::json!({"info_cache": cache});
        if let Some(last) = last_used {
            profile["last_used"] = serde_json::json!(last);
        }
        std::fs::write(
            root.join("Local State"),
            serde_json::to_vec(&serde_json::json!({"profile": profile})).unwrap(),
        )
        .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;

    #[test]
    fn s017_r01_profiles_from_local_state_and_disk() {
        let tmp = TempDir::new("profiles");
        user_data_dir(
            tmp.path(),
            &[("Profile 2", "Trabajo"), ("Profile 1", "Gus")],
            Some("Profile 2"),
        );
        // A Default present on disk but absent from Local State is still a profile.
        std::fs::create_dir_all(tmp.path().join("Default/Network")).unwrap();
        std::fs::write(tmp.path().join("Default/Network/Cookies"), b"").unwrap();
        // Directories that are not profiles are ignored.
        std::fs::create_dir_all(tmp.path().join("Crashpad")).unwrap();
        std::fs::create_dir_all(tmp.path().join("Profile 9")).unwrap();
        let installation = read_installation(tmp.path(), Some(BrowserKind::Chrome)).unwrap();
        assert_eq!(
            installation.profile_dirs(),
            vec!["Default", "Profile 1", "Profile 2"]
        );
        assert_eq!(installation.profiles[1].name.as_deref(), Some("Gus"));
        assert_eq!(installation.last_used.as_deref(), Some("Profile 2"));
        assert_eq!(installation.default_profile().as_deref(), Some("Profile 2"));
        assert!(read_installation(&tmp.path().join("missing"), None).is_none());
    }

    #[test]
    fn s017_default_profile_rules() {
        let tmp = TempDir::new("defprof");
        user_data_dir(
            tmp.path(),
            &[("Default", "A"), ("Profile 1", "B")],
            Some("Profile 7"),
        );
        let inst = read_installation(tmp.path(), None).unwrap();
        // last_used naming a missing profile is ignored; Default wins.
        assert_eq!(inst.last_used, None);
        assert_eq!(inst.default_profile().as_deref(), Some("Default"));
        let tmp = TempDir::new("single");
        user_data_dir(tmp.path(), &[("Profile 3", "Solo")], None);
        let inst = read_installation(tmp.path(), None).unwrap();
        assert_eq!(inst.default_profile().as_deref(), Some("Profile 3"));
        let tmp = TempDir::new("ambiguous");
        user_data_dir(tmp.path(), &[("Profile 1", "A"), ("Profile 2", "B")], None);
        assert_eq!(
            read_installation(tmp.path(), None)
                .unwrap()
                .default_profile(),
            None
        );
    }

    #[test]
    fn s017_desktop_ids_and_dir_inference() {
        assert_eq!(
            browser_for_desktop_id("google-chrome.desktop\n"),
            Some(BrowserKind::Chrome)
        );
        assert_eq!(
            browser_for_desktop_id("brave-browser.desktop"),
            Some(BrowserKind::Brave)
        );
        assert_eq!(
            browser_for_desktop_id("chromium-browser.desktop"),
            Some(BrowserKind::Chromium)
        );
        assert_eq!(
            browser_for_desktop_id("microsoft-edge-beta.desktop"),
            Some(BrowserKind::Edge)
        );
        assert_eq!(
            browser_for_desktop_id("vivaldi-stable.desktop"),
            Some(BrowserKind::Vivaldi)
        );
        assert_eq!(browser_for_desktop_id("firefox.desktop"), None);
        assert_eq!(
            infer_browser_from_dir(Path::new("/h/.config/BraveSoftware/Brave-Browser")),
            Some(BrowserKind::Brave)
        );
        assert_eq!(
            infer_browser_from_dir(Path::new("/h/.config/google-chrome")),
            Some(BrowserKind::Chrome)
        );
        assert_eq!(infer_browser_from_dir(Path::new("/tmp/synthetic")), None);
    }

    // Unix paths ("/x" is not absolute on Windows); the crate reads Linux profiles.
    #[cfg(unix)]
    #[test]
    fn s017_config_home_prefers_absolute_xdg() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(
            config_home(&env(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")])),
            Some("/x".into())
        );
        assert_eq!(
            config_home(&env(&[("XDG_CONFIG_HOME", "rel"), ("HOME", "/h")])),
            Some("/h/.config".into())
        );
        assert_eq!(config_home(&env(&[])), None);
    }

    #[test]
    fn s017_private_copy_is_0700_and_removed() {
        let tmp = TempDir::new("copy");
        let db = tmp.path().join("Cookies");
        std::fs::write(&db, b"db").unwrap();
        std::fs::write(tmp.path().join("Cookies-wal"), b"wal").unwrap();
        let dir;
        {
            let copy = PrivateCopy::of(&db).unwrap();
            dir = copy.dir().to_path_buf();
            assert_eq!(std::fs::read(copy.path()).unwrap(), b"db");
            assert!(dir.join("store.sqlite-wal").is_file());
            assert!(!dir.join("store.sqlite-journal").exists());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
                    0o700
                );
                assert_eq!(
                    std::fs::metadata(copy.path()).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
        }
        assert!(!dir.exists());
        assert_eq!(
            PrivateCopy::of(&tmp.path().join("none"))
                .err()
                .unwrap()
                .code,
            "COOKIE_DB_UNREADABLE"
        );
    }

    #[test]
    fn s017_cookie_db_supports_both_layouts() {
        let tmp = TempDir::new("layout");
        assert_eq!(cookie_db(tmp.path()), None);
        std::fs::write(tmp.path().join("Cookies"), b"").unwrap();
        assert_eq!(cookie_db(tmp.path()), Some(tmp.path().join("Cookies")));
        std::fs::create_dir_all(tmp.path().join("Network")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(tmp.path().join("Network/Cookies"), b"").unwrap();
        assert_eq!(
            cookie_db(tmp.path()),
            Some(tmp.path().join("Network/Cookies"))
        );
    }
}
