//! Spec 042 C02: reading and replacing client config files.
//!
//! A write goes to a temporary file in the same directory (with the original's permissions,
//! or `new_mode` for a new file), is synced, the original is checked again against the
//! previewed fingerprint and only then renamed over it; the directory is synced last. Any
//! failure leaves the original as it was. A symlinked config is written through to its
//! target, so the link stays a link.

use super::ConnectError;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Fingerprint of a file that does not exist.
pub const ABSENT: &str = "absent";

/// sha256 hex of the bytes, or [`ABSENT`].
pub fn fingerprint(bytes: Option<&[u8]>) -> String {
    match bytes {
        None => ABSENT.to_string(),
        Some(bytes) => Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    }
}

/// The file's bytes; `None` when it does not exist.
pub fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, ConnectError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(ConnectError::new(
            "CONFIG_INVALID",
            format!("cannot read {}: {error}", path.display()),
            "Check the file's permissions, then run the command again.",
        )),
    }
}

fn changed(path: &Path) -> ConnectError {
    ConnectError::new(
        "CONFIG_CHANGED",
        format!("{} changed since the preview", path.display()),
        "Run the preview again, review the new plan and apply with its fingerprint.",
    )
}

fn write_failed(path: &Path, error: impl std::fmt::Display) -> ConnectError {
    ConnectError::new(
        "WRITE_FAILED",
        format!("cannot write {}: {error}", path.display()),
        "Nothing was changed. Check that the folder is writable, or copy the manual configuration instead (--manual).",
    )
}

/// The file actually written: a symlink's target, else the path itself.
fn real_path(path: &Path) -> Result<PathBuf, ConnectError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            std::fs::canonicalize(path).map_err(|error| write_failed(path, error))
        }
        _ => Ok(path.to_path_buf()),
    }
}

fn check_unchanged(path: &Path, expected: &str) -> Result<(), ConnectError> {
    let now = read_optional(path)?;
    if fingerprint(now.as_deref()) != expected {
        return Err(changed(path));
    }
    Ok(())
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    path.with_file_name(format!(".{name}.nautaz-{}-{nanos}.tmp", std::process::id()))
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = std::fs::File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Write `bytes` to a new temporary file next to `path` with `mode`, synced.
fn write_temp(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let tmp = temp_path(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let result = (|| {
        let mut file = options.open(&tmp)?;
        // `mode` is filtered by the umask on create; set it exactly.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        file.write_all(bytes)?;
        file.sync_all()
    })();
    match result {
        Ok(()) => Ok(tmp),
        Err(error) => {
            let _ = std::fs::remove_file(&tmp);
            Err(error)
        }
    }
}

/// Replace `path` with `bytes` if its fingerprint is still `expected`.
pub fn write_replacing(
    path: &Path,
    bytes: &[u8],
    expected: &str,
    new_mode: u32,
) -> Result<(), ConnectError> {
    let path = real_path(path)?;
    check_unchanged(&path, expected)?;
    let mode = match std::fs::metadata(&path) {
        #[cfg(unix)]
        Ok(meta) => {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o7777
        }
        #[cfg(not(unix))]
        Ok(_) => new_mode,
        Err(_) => new_mode,
    };
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|error| write_failed(&path, error))?;
    let tmp = write_temp(&path, bytes, mode).map_err(|error| write_failed(&path, error))?;
    // Last look right before the rename: a concurrent edit wins over ours.
    if let Err(error) = check_unchanged(&path, expected) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(write_failed(&path, error));
    }
    sync_dir(dir);
    Ok(())
}

/// Private Nautaz state (`connections.json`, `mcp-clients/*.json`): 0600 in a 0700 folder.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir)?;
    }
    let tmp = write_temp(path, bytes, 0o600)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    if let Some(dir) = path.parent() {
        sync_dir(dir);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fresh private directory for one test.
    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nautaz-s042-{}-{name}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn s042_c02_fingerprint_is_sha256_or_absent() {
        assert_eq!(fingerprint(None), ABSENT);
        assert_eq!(
            fingerprint(Some(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let dir = scratch("fp");
        assert_eq!(read_optional(&dir.join("missing.json")).unwrap(), None);
        std::fs::write(dir.join("a.json"), b"{}").unwrap();
        assert_eq!(
            read_optional(&dir.join("a.json")).unwrap(),
            Some(b"{}".to_vec())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn s042_c02_new_and_replaced_files_keep_sane_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("perm");
        let new = dir.join("sub dir").join("mcp.json");
        write_replacing(&new, b"{}\n", ABSENT, 0o600).unwrap();
        assert_eq!(std::fs::read(&new).unwrap(), b"{}\n");
        assert_eq!(
            std::fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let existing = dir.join("existing.json");
        std::fs::write(&existing, b"{\"a\":1}").unwrap();
        std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o640)).unwrap();
        let fp = fingerprint(Some(b"{\"a\":1}"));
        write_replacing(&existing, b"{\"a\":2}", &fp, 0o600).unwrap();
        assert_eq!(std::fs::read(&existing).unwrap(), b"{\"a\":2}");
        assert_eq!(
            std::fs::metadata(&existing).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(entries(&dir), ["existing.json", "sub dir"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn s042_c02_changed_file_is_not_overwritten() {
        let dir = scratch("changed");
        let path = dir.join("mcp.json");
        std::fs::write(&path, b"{\"user\":\"edit\"}").unwrap();
        let stale = fingerprint(Some(b"{}"));
        let error = write_replacing(&path, b"{\"x\":1}", &stale, 0o600).unwrap_err();
        assert_eq!(error.code, "CONFIG_CHANGED");
        assert!(!error.action.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"user\":\"edit\"}");
        // Created meanwhile: also a change.
        let created = dir.join("new.json");
        std::fs::write(&created, b"{}").unwrap();
        assert_eq!(
            write_replacing(&created, b"{\"x\":1}", ABSENT, 0o600)
                .unwrap_err()
                .code,
            "CONFIG_CHANGED"
        );
        assert_eq!(entries(&dir), ["mcp.json", "new.json"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn s042_c02_write_failure_leaves_the_original_intact() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("readonly");
        let path = dir.join("mcp.json");
        std::fs::write(&path, b"{\"keep\":true}").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let fp = fingerprint(Some(b"{\"keep\":true}"));
        let result = write_replacing(&path, b"{}", &fp, 0o600);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = result.unwrap_err();
        assert_eq!(error.code, "WRITE_FAILED");
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"keep\":true}");
        assert_eq!(entries(&dir), ["mcp.json"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn s042_c02_symlinked_config_is_written_through() {
        let dir = scratch("link");
        let real = dir.join("dotfiles-mcp.json");
        std::fs::write(&real, b"{}").unwrap();
        let link = dir.join("mcp.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_replacing(&link, b"{\"a\":1}", &fingerprint(Some(b"{}")), 0o600).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&real).unwrap(), b"{\"a\":1}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn s042_c02_private_state_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("private");
        let path = dir.join("nautaz").join("connections.json");
        write_private(&path, b"{}").unwrap();
        write_private(&path, b"{\"v\":1}").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"v\":1}");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(entries(path.parent().unwrap()), ["connections.json"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
