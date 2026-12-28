//! Profile selection and per-process CEF cache isolation (F53).
//!
//! Default mode creates a unique temporary directory per process and removes it on clean
//! shutdown. `NAUTAZ_PROFILE` or `--profile` selects a persistent directory. Every profile is
//! guarded by an OS advisory lock on `.nautaz-profile.lock`; the file contains the owner PID.
//! A leftover lock file from a dead process is harmless: acquisition succeeds because the OS
//! lock disappeared, then the file is overwritten. A live owner returns `PROFILE_BUSY`.

use crate::file_lock::FileLock;
use nautaz_protocol::CommandError;
use serde::Serialize;
use std::{
    ffi::OsStr,
    fs::{File, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

pub const ENV_PROFILE: &str = "NAUTAZ_PROFILE";
pub const LOCK_FILE: &str = ".nautaz-profile.lock";
const TEMP_PREFIX: &str = "nautaz-profile";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProfileMode {
    Temporary,
    Persistent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSelection {
    pub mode: ProfileMode,
    pub path: PathBuf,
    pub pid: u32,
}
impl ProfileSelection {
    pub fn info(&self) -> ProfileInfo {
        let name = self
            .path
            .file_name()
            .and_then(OsStr::to_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("profile")
            .to_string();
        ProfileInfo {
            mode: self.mode,
            name,
        }
    }
}

/// Safe capability data: mode and name only, never the full profile path.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProfileInfo {
    #[serde(rename = "profileMode")]
    pub mode: ProfileMode,
    #[serde(rename = "profileName")]
    pub name: String,
}

fn profile_invalid(path: &Path, message: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "PROFILE_INVALID",
        format!("Profile {} is invalid: {message}", path.display()),
    )
}

fn profile_busy(path: &Path, owner: &str) -> CommandError {
    CommandError::new(
        "PROFILE_BUSY",
        format!("Profile {} is already in use ({owner})", path.display()),
    )
}

fn valid_nonce(nonce: &str) -> bool {
    !nonce.is_empty()
        && nonce
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Resolve the profile from CLI (`--profile`) first, then `NAUTAZ_PROFILE`, then a unique
/// temporary directory. Pure enough to test without CEF.
pub fn select_profile(
    cli: Option<&Path>,
    env: Option<&OsStr>,
    pid: u32,
    nonce: &str,
) -> Result<ProfileSelection, CommandError> {
    if let Some(path) = cli {
        if path.as_os_str().is_empty() {
            return Err(CommandError::new(
                "PROFILE_INVALID",
                "--profile requires a non-empty directory",
            ));
        }
        return persistent_selection(path, pid);
    }
    if let Some(value) = env {
        if value.is_empty() {
            return Err(CommandError::new(
                "PROFILE_INVALID",
                format!("{ENV_PROFILE} cannot be empty"),
            ));
        }
        return persistent_selection(Path::new(value), pid);
    }
    if !valid_nonce(nonce) {
        return Err(CommandError::new(
            "PROFILE_INVALID",
            "internal temporary profile nonce is invalid",
        ));
    }
    let path = std::env::temp_dir().join(format!("{TEMP_PREFIX}-{pid}-{nonce}"));
    Ok(ProfileSelection {
        mode: ProfileMode::Temporary,
        path,
        pid,
    })
}

fn persistent_selection(path: &Path, pid: u32) -> Result<ProfileSelection, CommandError> {
    let path = std::path::absolute(path).map_err(|error| profile_invalid(path, error))?;
    Ok(ProfileSelection {
        mode: ProfileMode::Persistent,
        path,
        pid,
    })
}

/// Holds the profile directory lock for the process lifetime. Temporary profiles are removed
/// by `finish` (or Drop on early exits); persistent profiles are never deleted.
#[derive(Debug)]
pub struct ProfileGuard {
    selection: ProfileSelection,
    lock: Option<FileLock>,
    cleaned: bool,
}
impl ProfileGuard {
    pub fn acquire(selection: ProfileSelection) -> Result<Self, CommandError> {
        std::fs::create_dir_all(&selection.path)
            .map_err(|error| profile_invalid(&selection.path, error))?;
        if selection.mode == ProfileMode::Temporary {
            set_private_dir_permissions(&selection.path)?;
        }
        let lock_path = selection.path.join(LOCK_FILE);
        let file =
            open_lock_file(&lock_path).map_err(|error| profile_invalid(&selection.path, error))?;
        let Some(mut lock) =
            FileLock::try_new(file).map_err(|error| profile_invalid(&selection.path, error))?
        else {
            let owner = std::fs::read_to_string(&lock_path)
                .ok()
                .and_then(|text| {
                    text.lines()
                        .next()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| "unknown owner".to_string());
            return Err(profile_busy(&selection.path, &owner));
        };
        let file = lock.file();
        file.set_len(0)
            .and_then(|_| file.seek(SeekFrom::Start(0)).map(|_| ()))
            .and_then(|_| writeln!(file, "pid={}", selection.pid))
            .map_err(|error| profile_invalid(&selection.path, error))?;
        Ok(Self {
            selection,
            lock: Some(lock),
            cleaned: false,
        })
    }
    pub fn info(&self) -> ProfileInfo {
        self.selection.info()
    }
    pub fn path(&self) -> &Path {
        &self.selection.path
    }
    pub fn mode(&self) -> ProfileMode {
        self.selection.mode
    }
    /// The folder of a temporary profile: nothing in it is kept after this process.
    pub fn disposable(&self) -> Option<PathBuf> {
        (self.selection.mode == ProfileMode::Temporary).then(|| self.selection.path.clone())
    }
    /// Release the lock and remove a temporary profile. Persistent profiles are kept.
    pub fn finish(mut self) -> Result<(), CommandError> {
        self.release();
        self.cleanup()
    }
    fn release(&mut self) {
        self.lock.take();
    }
    fn cleanup(&mut self) -> Result<(), CommandError> {
        if self.cleaned {
            return Ok(());
        }
        self.cleaned = true;
        if self.selection.mode == ProfileMode::Temporary && self.selection.path.exists() {
            std::fs::remove_dir_all(&self.selection.path)
                .map_err(|error| profile_invalid(&self.selection.path, error))?;
        }
        Ok(())
    }
}
impl Drop for ProfileGuard {
    fn drop(&mut self) {
        self.release();
        let _ = self.cleanup();
    }
}

fn open_lock_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn set_private_dir_permissions(path: &Path) -> Result<(), CommandError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| profile_invalid(path, error))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::ffi::OsStr;
    use std::path::Path;

    fn unique_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "nautaz-profile-test-{name}-{}",
            uuid::Uuid::new_v4()
        ))
    }

    #[test]
    fn f53_profile_selection_prefers_cli_and_handles_env() {
        let cli = unique_dir("cli");
        let env = unique_dir("env");
        let selected = select_profile(Some(&cli), Some(env.as_os_str()), 42, "nonce").unwrap();
        assert_eq!(selected.mode, ProfileMode::Persistent);
        assert_eq!(selected.path, cli);
        assert_eq!(
            selected.info().name,
            selected.path.file_name().unwrap().to_string_lossy()
        );

        let selected = select_profile(None, Some(env.as_os_str()), 42, "nonce").unwrap();
        assert_eq!(selected.mode, ProfileMode::Persistent);
        assert_eq!(selected.path, env);

        let selected = select_profile(None, None, 42, "nonce-one").unwrap();
        assert_eq!(selected.mode, ProfileMode::Temporary);
        assert!(selected.path.starts_with(std::env::temp_dir()));
        assert!(selected.path.to_string_lossy().contains("42"));
        assert!(selected.path.to_string_lossy().contains("nonce-one"));
    }

    #[test]
    fn f53_temp_profiles_are_unique_per_process_selection() {
        let a = select_profile(None, None, 7, "alpha").unwrap();
        let b = select_profile(None, None, 7, "beta").unwrap();
        let c = select_profile(None, None, 8, "alpha").unwrap();
        assert_ne!(a.path, b.path);
        assert_ne!(a.path, c.path);
        let again = select_profile(None, None, 7, "alpha").unwrap();
        assert_eq!(a.path, again.path);
    }

    #[test]
    fn f53_profile_rejects_empty_and_unsafe_arguments() {
        for error in [
            select_profile(None, Some(OsStr::new("")), 1, "nonce").unwrap_err(),
            select_profile(Some(Path::new("")), None, 1, "nonce").unwrap_err(),
            select_profile(None, None, 1, "").unwrap_err(),
            select_profile(None, None, 1, "../escape").unwrap_err(),
        ] {
            assert_eq!(error.code, "PROFILE_INVALID", "{error:?}");
        }
    }

    // Windows returns OS error 33 when the lock file is opened while another handle holds it.
    // Cross-platform locking is tracked by S3 (F45/F47).
    #[cfg(unix)]
    #[test]
    fn f53_persistent_lock_contention_and_stale_recovery() {
        let dir = unique_dir("persistent");
        let selection = select_profile(Some(&dir), None, 123, "nonce").unwrap();
        let first = ProfileGuard::acquire(selection.clone()).unwrap();
        assert!(dir.exists());
        let lock_text = std::fs::read_to_string(dir.join(LOCK_FILE)).unwrap();
        assert!(lock_text.contains("pid=123"), "{lock_text}");

        let error = ProfileGuard::acquire(selection.clone()).unwrap_err();
        assert_eq!(error.code, "PROFILE_BUSY");
        assert!(
            error.message.contains(&dir.to_string_lossy().to_string()),
            "{error:?}"
        );
        assert!(error.message.contains("pid=123"), "{error:?}");

        drop(first);
        // The lock file still exists with a stale PID; the OS lock is gone.
        assert!(dir.join(LOCK_FILE).exists());
        let second = ProfileGuard::acquire(selection.clone()).unwrap();
        drop(second);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f53_temp_guard_cleans_up_but_persistent_profile_is_kept() {
        let temp_selection = select_profile(None, None, 55, "cleanup").unwrap();
        let temp_path = temp_selection.path.clone();
        let guard = ProfileGuard::acquire(temp_selection).unwrap();
        assert!(temp_path.exists());
        drop(guard);
        assert!(!temp_path.exists(), "temporary profile must be removed");

        let dir = unique_dir("kept");
        let selection = select_profile(Some(&dir), None, 56, "nonce").unwrap();
        let guard = ProfileGuard::acquire(selection).unwrap();
        drop(guard);
        assert!(dir.exists(), "persistent profile must survive shutdown");
        assert!(dir.join(LOCK_FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f53_profile_path_that_is_a_file_is_invalid() {
        let dir = unique_dir("file");
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::fs::write(&dir, b"not a directory").unwrap();
        let selection = select_profile(Some(&dir), None, 1, "nonce").unwrap();
        let error = ProfileGuard::acquire(selection).unwrap_err();
        assert_eq!(error.code, "PROFILE_INVALID", "{error:?}");
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn f53_profile_info_shape_does_not_leak_full_path() {
        let dir = unique_dir("secret-home");
        let selection = select_profile(Some(&dir), None, 1, "nonce").unwrap();
        let info = selection.info();
        let value = serde_json::to_value(&info).unwrap();
        assert_eq!(value["profileMode"], "persistent");
        assert_eq!(
            value["profileName"].as_str().unwrap(),
            dir.file_name().unwrap().to_string_lossy()
        );
        assert!(value.get("profilePath").is_none());
        assert!(
            !value
                .to_string()
                .contains(&dir.parent().unwrap().to_string_lossy().to_string())
        );

        let temp = select_profile(None, None, 1, "nonce").unwrap().info();
        let value = serde_json::to_value(&temp).unwrap();
        assert_eq!(value["profileMode"], "temporary");
        assert!(
            value["profileName"]
                .as_str()
                .unwrap()
                .starts_with("nautaz-profile-")
        );
        assert!(json!(value).get("profilePath").is_none());
    }
}
