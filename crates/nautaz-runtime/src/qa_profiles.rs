//! Spec 042-B (C05): the folders and locks of the named QA profiles.
//!
//! Store: `NAUTAZ_QA_PROFILES_DIR` > `$XDG_DATA_HOME/nautaz/qa-profiles` >
//! `~/.local/share/nautaz/qa-profiles`, 0700 (macOS the same, next to the artifacts; spec
//! 042-C: on Windows `%LOCALAPPDATA%\nautaz\qa-profiles`, where XDG and HOME are absent). Each profile is `<store>/<name>/` with
//! `profile.json` (name and times, never values), the browser data in `data/` and the OS
//! lock `.nautaz-qa-profile.lock` (owner pid inside). The lock is held while a space uses
//! the profile, so a second space of this process or of another Nautaz gets
//! `PROFILE_BUSY`; a lock left by a dead process is free again (the OS drops it).
//!
//! Chromium only accepts a request-context folder inside the process root
//! (`root_cache_path`, temporary and per process by default) and resolves symbolic links
//! before checking (measured: a link is refused and the context falls back to memory). So
//! opening copies `data/` to `<root>/qa-profile-<name>/` (Chrome-style profiles are direct children of the root), the space runs there, and
//! closing the space (or the process) saves the folder back: copied next to `data/` and
//! swapped in, so a failed save never leaves half a profile. Caches are not copied. A
//! process killed with the space open keeps the profile as it was when it was opened.

use nautaz_protocol::{
    CommandError, MAX_QA_PROFILES, ProfilesQuery, profile_busy, validate_qa_profile_name,
};
use serde_json::{Value, json};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const ENV_QA_PROFILES_DIR: &str = "NAUTAZ_QA_PROFILES_DIR";
/// Folder name of the store under the data folder.
const STORE_DIR: &str = "qa-profiles";

/// Spec 042-B: the working copy of a profile inside the process browser root. Chrome-style
/// profiles must be direct children of the root (measured: a nested path is refused).
pub fn working_dir(root: &Path, name: &str) -> PathBuf {
    root.join(format!("qa-profile-{name}"))
}
const DATA_DIR: &str = "data";
const LOCK_FILE: &str = ".nautaz-qa-profile.lock";
const META_FILE: &str = "profile.json";
/// Chromium caches: rebuilt on demand, never worth copying or keeping.
const SKIPPED: [&str; 7] = [
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "GrShaderCache",
    "ShaderCache",
];

/// Copies `from` into `to` (created 0700): regular files and folders only, never links,
/// without the caches.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o700))?;
    }
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if SKIPPED.iter().any(|skip| name == *skip) {
            continue;
        }
        let kind = entry.file_type()?;
        let target = to.join(&name);
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

static BROWSER_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// The process browser root (`root_cache_path`), set once by the engine bootstrap.
pub fn set_browser_root(path: &Path) {
    let _ = BROWSER_ROOT.set(path.to_path_buf());
}

pub fn browser_root() -> Option<&'static Path> {
    BROWSER_ROOT.get().map(PathBuf::as_path)
}

/// Store folder from the environment and the user folders (pure: no I/O).
pub fn store_dir(
    env: Option<&std::ffi::OsStr>,
    xdg_data: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    let absolute = |path: &Path| path.is_absolute().then(|| path.to_path_buf());
    if let Some(dir) = env.map(Path::new).and_then(absolute) {
        return Some(dir);
    }
    if let Some(data) = xdg_data.and_then(absolute) {
        return Some(data.join("nautaz").join(STORE_DIR));
    }
    home.and_then(absolute)
        .map(|home| home.join(".local/share/nautaz").join(STORE_DIR))
}

/// Spec 042-C: the store folder for a platform, from its environment. Windows has no XDG
/// dirs or HOME: `%LOCALAPPDATA%` plays `$XDG_DATA_HOME`'s role (as for the artifacts).
pub fn store_dir_for(
    get: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    windows: bool,
) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|value| !value.is_empty());
    let data = non_empty("XDG_DATA_HOME")
        .or_else(|| windows.then(|| non_empty("LOCALAPPDATA")).flatten())
        .map(PathBuf::from);
    let home = non_empty("HOME").map(PathBuf::from);
    let env = non_empty(ENV_QA_PROFILES_DIR);
    store_dir(env.as_deref(), data.as_deref(), home.as_deref())
}

/// The store of this process.
pub fn default_store() -> Result<QaStore, CommandError> {
    store_dir_for(&|name| std::env::var_os(name), cfg!(windows))
        .map(QaStore::new)
        .ok_or_else(|| {
            CommandError::new(
                "PROFILE_INVALID",
                "No folder for QA profiles: set NAUTAZ_QA_PROFILES_DIR, HOME or LOCALAPPDATA",
            )
        })
}

fn io_error(what: &str, error: impl std::fmt::Display) -> CommandError {
    CommandError::new("PROFILE_INVALID", format!("QA profile {what}: {error}"))
}

fn not_found(name: &str) -> CommandError {
    CommandError::new(
        "PROFILE_NOT_FOUND",
        format!("No QA profile {name:?}; create it with profiles create"),
    )
}

/// The named profiles on disk.
#[derive(Debug, Clone)]
pub struct QaStore {
    dir: PathBuf,
}

/// A profile opened by a space: the lock (held until dropped) and the folder to give the
/// browser's request context.
#[derive(Debug)]
pub struct OpenProfile {
    pub name: String,
    pub context_path: PathBuf,
    /// The profile's `data/` folder in the store (saved back on drop).
    data: PathBuf,
    _lock: File,
}

impl OpenProfile {
    /// Saves the working copy into the store: copied to `data.saving/`, then swapped with
    /// `data/`. On error the previous `data/` stays.
    pub fn save(&self) -> std::io::Result<()> {
        let saving = self.data.with_extension("saving");
        let old = self.data.with_extension("old");
        for stale in [&saving, &old] {
            if std::fs::symlink_metadata(stale).is_ok() {
                std::fs::remove_dir_all(stale)?;
            }
        }
        copy_tree(&self.context_path, &saving)?;
        std::fs::rename(&self.data, &old)?;
        if let Err(error) = std::fs::rename(&saving, &self.data) {
            let _ = std::fs::rename(&old, &self.data);
            return Err(error);
        }
        std::fs::remove_dir_all(&old)
    }
}

impl Drop for OpenProfile {
    /// Closing the space (or the process) saves the profile, removes the working copy and
    /// then releases the lock (the field drops after this).
    fn drop(&mut self) {
        if let Err(error) = self.save() {
            eprintln!(
                "nautaz: warning: QA profile {:?} not saved: {error}",
                self.name
            );
        }
        let _ = std::fs::remove_dir_all(&self.context_path);
    }
}

impl QaStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn profile_dir(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Profiles in name order: `name`, `createdAt`, `lastUsedAt`, `busy` (locked by a
    /// process). Folders that are not valid profiles are ignored.
    pub fn list(&self) -> Result<Vec<Value>, CommandError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io_error("folder", error)),
        };
        let mut profiles = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let path = entry.path();
            // Real folders only (never a link planted in the store).
            let is_dir = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
            if validate_qa_profile_name(&name).is_err() || !is_dir {
                continue;
            }
            let Some(meta) = read_meta(&path) else {
                continue;
            };
            let busy = match try_lock(&path) {
                Ok(Some(_lock)) => false,
                Ok(None) => true,
                Err(_) => false,
            };
            profiles.push(json!({
                "name": name,
                "createdAt": meta["createdAt"],
                "lastUsedAt": meta["lastUsedAt"],
                "busy": busy,
            }));
        }
        profiles.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        Ok(profiles)
    }

    /// Creates an empty profile; `PROFILE_EXISTS` if the name is taken.
    pub fn create(&self, name: &str, now_ms: u64) -> Result<Value, CommandError> {
        validate_qa_profile_name(name)?;
        let dir = self.profile_dir(name);
        if std::fs::symlink_metadata(&dir).is_ok() {
            return Err(CommandError::new(
                "PROFILE_EXISTS",
                format!("QA profile {name:?} already exists"),
            ));
        }
        if self.list()?.len() >= MAX_QA_PROFILES {
            return Err(CommandError::new(
                "PROFILE_LIMIT",
                format!("At most {MAX_QA_PROFILES} QA profiles; delete one first"),
            ));
        }
        private_dir(&self.dir)?;
        private_dir(&dir)?;
        private_dir(&dir.join(DATA_DIR))?;
        let meta = json!({"name": name, "createdAt": now_ms, "lastUsedAt": null});
        write_meta(&dir, &meta)?;
        Ok(json!({"name": name, "createdAt": now_ms, "lastUsedAt": null, "busy": false}))
    }

    /// Deletes a profile and its sign-in data; `PROFILE_BUSY` while a space uses it.
    pub fn delete(&self, name: &str) -> Result<(), CommandError> {
        validate_qa_profile_name(name)?;
        let dir = self.profile_dir(name);
        if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) || read_meta(&dir).is_none() {
            return Err(not_found(name));
        }
        // Held while emptying the folder, so no process opens it half-way.
        let Some(lock) = try_lock(&dir)? else {
            return Err(profile_busy(name, "another space or Nautaz process"));
        };
        // Windows cannot remove a file that is still open, and the lock file is: empty the
        // folder first (the metadata before anything, so the profile stops existing for
        // `open`/`list`), then release the lock and remove the rest.
        let emptied = std::fs::remove_file(dir.join(META_FILE)).and_then(|_| {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                if entry.file_name() == LOCK_FILE {
                    continue;
                }
                if entry.file_type()?.is_dir() {
                    std::fs::remove_dir_all(entry.path())?;
                } else {
                    std::fs::remove_file(entry.path())?;
                }
            }
            Ok(())
        });
        drop(lock);
        emptied
            .and_then(|_| std::fs::remove_dir_all(&dir))
            .map_err(|error| io_error("delete", error))
    }

    /// Locks the profile for one space and links it under `root`; `PROFILE_BUSY` if any
    /// process holds it. The lock is released when the returned value is dropped.
    pub fn open(&self, name: &str, root: &Path, now_ms: u64) -> Result<OpenProfile, CommandError> {
        validate_qa_profile_name(name)?;
        let dir = self.profile_dir(name);
        let Some(mut meta) = std::fs::symlink_metadata(&dir)
            .is_ok_and(|m| m.is_dir())
            .then(|| read_meta(&dir))
            .flatten()
        else {
            return Err(not_found(name));
        };
        let Some(lock) = try_lock(&dir)? else {
            return Err(profile_busy(name, "another space or Nautaz process"));
        };
        let data = dir.join(DATA_DIR);
        private_dir(&data)?;
        let working = working_dir(root, name);
        // Whatever is at the working path is replaced, never followed.
        if let Ok(existing) = std::fs::symlink_metadata(&working) {
            let removed = if existing.is_dir() {
                std::fs::remove_dir_all(&working)
            } else {
                std::fs::remove_file(&working)
            };
            removed.map_err(|error| io_error("working copy", error))?;
        }
        copy_tree(&data, &working).map_err(|error| io_error("working copy", error))?;
        meta["lastUsedAt"] = json!(now_ms);
        write_meta(&dir, &meta)?;
        Ok(OpenProfile {
            name: name.to_owned(),
            context_path: working,
            data,
            _lock: lock,
        })
    }

    /// `profiles` result (list/create/delete); `busy` lists the profiles open here.
    pub fn execute(
        &self,
        query: &ProfilesQuery,
        open_here: &[(String, String)],
        now_ms: u64,
    ) -> Result<Value, CommandError> {
        query.validate()?;
        let result = match query.action.as_str() {
            "create" => {
                json!({"created": self.create(query.name.as_deref().unwrap_or_default(), now_ms)?})
            }
            "delete" => {
                let name = query.name.as_deref().unwrap_or_default();
                if let Some((_, space)) = open_here.iter().find(|(n, _)| n == name) {
                    return Err(profile_busy(name, &format!("space {space}")));
                }
                self.delete(name)?;
                json!({"deleted": name})
            }
            _ => json!({}),
        };
        let mut result = result;
        let mut profiles = self.list()?;
        for profile in &mut profiles {
            let space = open_here
                .iter()
                .find(|(n, _)| Some(n.as_str()) == profile["name"].as_str())
                .map(|(_, space)| space.clone());
            profile["space"] = json!(space);
        }
        result["profiles"] = json!(profiles);
        result["max"] = json!(MAX_QA_PROFILES);
        Ok(result)
    }
}

fn lock_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn private_dir(path: &Path) -> Result<(), CommandError> {
    std::fs::create_dir_all(path).map_err(|error| io_error("folder", error))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| io_error("folder", error))?;
    }
    Ok(())
}

/// Takes the profile lock; `Ok(None)` if another open file holds it.
fn try_lock(dir: &Path) -> Result<Option<File>, CommandError> {
    let mut file = lock_file(&dir.join(LOCK_FILE)).map_err(|error| io_error("lock", error))?;
    match file.try_lock() {
        Ok(()) => {
            let _ = file
                .set_len(0)
                .and_then(|_| file.seek(SeekFrom::Start(0)).map(|_| ()))
                .and_then(|_| writeln!(file, "pid={}", std::process::id()));
            Ok(Some(file))
        }
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(io_error("lock", error)),
    }
}

fn read_meta(dir: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(dir.join(META_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_meta(dir: &Path, meta: &Value) -> Result<(), CommandError> {
    let tmp = dir.join(format!("{META_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(meta).unwrap_or_default())
        .and_then(|_| std::fs::rename(&tmp, dir.join(META_FILE)))
        .map_err(|error| io_error("metadata", error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn temp(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nautaz-qa-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `path` made absolute on the host: a drive in front on Windows, as is elsewhere.
    fn abs(path: &str) -> String {
        if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_string()
        }
    }

    #[test]
    fn s042b_c05_store_folder_precedence() {
        let home = PathBuf::from(abs("/home/u"));
        let home = Some(home.as_path());
        let data = PathBuf::from(abs("/d"));
        assert_eq!(
            store_dir(Some(OsStr::new(&abs("/x/qa"))), Some(&data), home),
            Some(PathBuf::from(abs("/x/qa")))
        );
        assert_eq!(
            store_dir(None, Some(&data), home),
            Some(PathBuf::from(abs("/d/nautaz/qa-profiles")))
        );
        assert_eq!(
            store_dir(None, None, home),
            Some(PathBuf::from(abs(
                "/home/u/.local/share/nautaz/qa-profiles"
            )))
        );
        // Relative or empty values are ignored, like the XDG spec says.
        assert_eq!(
            store_dir(Some(OsStr::new("rel")), Some(Path::new("d")), home),
            Some(PathBuf::from(abs(
                "/home/u/.local/share/nautaz/qa-profiles"
            )))
        );
        assert_eq!(store_dir(Some(OsStr::new("")), None, None), None);
        if cfg!(windows) {
            // A root without a drive is relative to the current drive: ignored too.
            assert_eq!(store_dir(Some(OsStr::new("/x/qa")), None, None), None);
        }
    }

    #[test]
    fn s042c_qa_profile_store_per_platform() {
        let env = |pairs: &[(&'static str, &str)]| {
            let pairs: Vec<(&'static str, String)> =
                pairs.iter().map(|(k, v)| (*k, abs(v))).collect();
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| std::ffi::OsString::from(v))
            }
        };
        // Windows: %LOCALAPPDATA%\nautaz\qa-profiles (no HOME there).
        assert_eq!(
            store_dir_for(&env(&[("LOCALAPPDATA", "/lad")]), true),
            Some(PathBuf::from(abs("/lad/nautaz/qa-profiles")))
        );
        // The override and XDG still win on Windows; LOCALAPPDATA means nothing elsewhere.
        assert_eq!(
            store_dir_for(
                &env(&[("LOCALAPPDATA", "/lad"), (ENV_QA_PROFILES_DIR, "/o")]),
                true
            ),
            Some(PathBuf::from(abs("/o")))
        );
        assert_eq!(
            store_dir_for(
                &env(&[("LOCALAPPDATA", "/lad"), ("XDG_DATA_HOME", "/d")]),
                true
            ),
            Some(PathBuf::from(abs("/d/nautaz/qa-profiles")))
        );
        assert_eq!(
            store_dir_for(&env(&[("LOCALAPPDATA", "/lad")]), false),
            None
        );
        // macOS and Linux: the same rule (next to the artifacts in ~/.local/share).
        assert_eq!(
            store_dir_for(&env(&[("HOME", "/Users/u")]), false),
            Some(PathBuf::from(abs(
                "/Users/u/.local/share/nautaz/qa-profiles"
            )))
        );
    }

    #[test]
    fn s042b_c05_create_list_delete_never_store_values() {
        let store = QaStore::new(temp("store").join("qa-profiles"));
        assert!(store.list().unwrap().is_empty());
        let created = store.create("staging", 1000).unwrap();
        assert_eq!(created["name"], "staging");
        assert_eq!(created["createdAt"], 1000);
        assert_eq!(
            store.create("staging", 1001).unwrap_err().code,
            "PROFILE_EXISTS"
        );
        assert_eq!(store.create("Bad", 1).unwrap_err().code, "INVALID_ARGUMENT");
        store.create("admin", 1002).unwrap();
        // A stray folder or file in the store is not a profile.
        std::fs::create_dir_all(store.dir().join("Stray Folder")).unwrap();
        std::fs::write(store.dir().join("notes.txt"), "x").unwrap();
        let names: Vec<String> = store
            .list()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["admin", "staging"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.dir().join("staging"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        store.delete("staging").unwrap();
        assert_eq!(
            store.delete("staging").unwrap_err().code,
            "PROFILE_NOT_FOUND"
        );
        assert!(!store.dir().join("staging").exists());
        let _ = std::fs::remove_dir_all(store.dir().parent().unwrap());
    }

    #[test]
    fn s042b_c05_profiles_are_bounded() {
        let store = QaStore::new(temp("bounded"));
        for i in 0..MAX_QA_PROFILES {
            store.create(&format!("p{i}"), 1).unwrap();
        }
        assert_eq!(
            store.create("one-more", 1).unwrap_err().code,
            "PROFILE_LIMIT"
        );
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn s042b_c05_open_locks_links_and_releases() {
        let store = QaStore::new(temp("open").join("store"));
        let root = temp("root");
        store.create("qa", 1).unwrap();
        assert_eq!(
            store.open("nope", &root, 2).unwrap_err().code,
            "PROFILE_NOT_FOUND"
        );
        let data = store.dir().join("qa").join(DATA_DIR);
        std::fs::write(data.join("Cookies"), "before").unwrap();
        std::fs::create_dir_all(data.join("Cache")).unwrap();
        std::fs::write(data.join("Cache").join("big"), "cache").unwrap();
        let open = store.open("qa", &root, 3).unwrap();
        assert_eq!(open.context_path, working_dir(&root, "qa"));
        // A real folder inside the root (Chromium resolves links), with the data copied
        // in and the caches left out.
        let meta = std::fs::symlink_metadata(&open.context_path).unwrap();
        assert!(meta.is_dir() && !meta.file_type().is_symlink());
        assert_eq!(
            std::fs::read_to_string(open.context_path.join("Cookies")).unwrap(),
            "before"
        );
        assert!(!open.context_path.join("Cache").exists());
        // A second opener (this process or another) is refused while it is held.
        let busy = store.open("qa", &root, 4).unwrap_err();
        assert_eq!(busy.code, "PROFILE_BUSY");
        assert_eq!(store.delete("qa").unwrap_err().code, "PROFILE_BUSY");
        let listed = store.list().unwrap();
        assert_eq!(listed[0]["busy"], true);
        assert_eq!(listed[0]["lastUsedAt"], 3);
        // The browser signs in: closing saves the working copy back and removes it.
        std::fs::write(open.context_path.join("Cookies"), "signed-in").unwrap();
        std::fs::create_dir_all(open.context_path.join("Local Storage")).unwrap();
        std::fs::write(open.context_path.join("Local Storage").join("x.log"), "ls").unwrap();
        let working = open.context_path.clone();
        drop(open);
        assert_eq!(
            std::fs::read_to_string(data.join("Cookies")).unwrap(),
            "signed-in"
        );
        assert!(data.join("Local Storage").join("x.log").exists());
        assert!(!data.join("Cache").exists(), "caches are not kept");
        assert!(!working.exists());
        assert!(!data.with_extension("saving").exists() && !data.with_extension("old").exists());
        // Released: open again, with the saved data.
        let again = store.open("qa", &root, 5).unwrap();
        assert_eq!(
            std::fs::read_to_string(again.context_path.join("Cookies")).unwrap(),
            "signed-in"
        );
        drop(again);
        // Removing the temporary root never removes the profile.
        std::fs::remove_dir_all(&root).unwrap();
        assert!(data.join("Cookies").exists());
        let _ = std::fs::remove_dir_all(store.dir().parent().unwrap());
    }

    #[test]
    fn s042b_c05_open_refuses_a_link_that_points_elsewhere() {
        let store = QaStore::new(temp("hijack").join("store"));
        let root = temp("hijack-root");
        store.create("qa", 1).unwrap();
        let elsewhere = temp("elsewhere");
        std::fs::create_dir_all(&root).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, working_dir(&root, "qa")).unwrap();
        std::fs::write(elsewhere.join("keep"), "x").unwrap();
        // A link at the working path is replaced by a real folder, never followed.
        let open = store.open("qa", &root, 2).unwrap();
        let meta = std::fs::symlink_metadata(&open.context_path).unwrap();
        assert!(meta.is_dir() && !meta.file_type().is_symlink());
        assert!(elsewhere.join("keep").exists());
        drop(open);
        for dir in [
            &root,
            &elsewhere,
            &store.dir().parent().unwrap().to_path_buf(),
        ] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn s042b_c05_execute_reports_which_space_holds_each_profile() {
        let store = QaStore::new(temp("exec"));
        let q = |v: Value| serde_json::from_value::<ProfilesQuery>(v).unwrap();
        let created = store
            .execute(&q(json!({"action":"create","name":"qa"})), &[], 1)
            .unwrap();
        assert_eq!(created["created"]["name"], "qa");
        let open = [("qa".to_owned(), "s1".to_owned())];
        let listed = store.execute(&q(json!({})), &open, 2).unwrap();
        assert_eq!(listed["profiles"][0]["space"], "s1");
        let busy = store
            .execute(
                &q(json!({"action":"delete","name":"qa","confirm":true})),
                &open,
                3,
            )
            .unwrap_err();
        assert_eq!(busy.code, "PROFILE_BUSY");
        let deleted = store
            .execute(
                &q(json!({"action":"delete","name":"qa","confirm":true})),
                &[],
                4,
            )
            .unwrap();
        assert_eq!(deleted["deleted"], "qa");
        assert!(deleted["profiles"].as_array().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(store.dir());
    }
}
