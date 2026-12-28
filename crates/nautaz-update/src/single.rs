//! Spec 059 (A07): replaces a Nautaz that is one file (AppImage) where it is. The rename is
//! the only step that changes what runs; the old file stays as `<name>.previous`.

use crate::artifact::open_verified;
use crate::manifest::ArtifactRef;
use crate::{Result, UpdateError, io_error};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

fn sibling(target: &Path, prefix: &str, suffix: &str) -> PathBuf {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    target.with_file_name(format!("{prefix}{name}{suffix}"))
}

pub fn previous(target: &Path) -> PathBuf {
    sibling(target, "", ".previous")
}

fn failed(what: &str, path: &Path, error: std::io::Error) -> UpdateError {
    io_error("INSTALL_IO", &format!("{what} {}", path.display()), error)
}

/// Copies the verified artifact next to `target`, lets `test` run it there and puts it in
/// place.
pub fn replace(
    target: &Path,
    artifact: &Path,
    expected: &ArtifactRef,
    test: &mut dyn FnMut(&Path) -> Result<()>,
) -> Result<()> {
    let new = sibling(target, ".", ".new");
    let _ = fs::remove_file(&new);
    let result = (|| {
        let mut from = open_verified(artifact, expected)?;
        let mode = fs::metadata(target)
            .map_err(|e| failed("stat", target, e))?
            .permissions()
            .mode();
        let mut to = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&new)
            .map_err(|e| failed("create", &new, e))?;
        std::io::copy(&mut from, &mut to)
            .and_then(|_| to.flush())
            .and_then(|()| to.set_permissions(fs::Permissions::from_mode(mode & 0o777 | 0o100)))
            .and_then(|()| to.sync_all())
            .map_err(|e| failed("write", &new, e))?;
        // An executable open for writing cannot run.
        drop(to);
        open_verified(&new, expected)?;
        test(&new)?;
        let old = previous(target);
        let _ = fs::remove_file(&old);
        // Not every filesystem has hard links.
        fs::hard_link(target, &old)
            .or_else(|_| fs::copy(target, &old).map(drop))
            .map_err(|e| failed("keep", &old, e))?;
        fs::rename(&new, target).map_err(|e| failed("replace", target, e))?;
        sync_parent(target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

/// Puts the previous file back.
pub fn rollback(target: &Path) -> Result<()> {
    let old = previous(target);
    if !old.is_file() {
        return Err(UpdateError::new(
            "ROLLBACK_UNAVAILABLE",
            format!("{} is not there", old.display()),
        ));
    }
    fs::rename(&old, target).map_err(|e| failed("restore", target, e))?;
    sync_parent(target)
}

fn sync_parent(path: &Path) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::File::open(dir)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| failed("sync", dir, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact::sha256_file;
    use crate::testutil::TempDir;

    struct Files {
        temp: TempDir,
        expected: ArtifactRef,
    }

    impl Files {
        fn new() -> Self {
            let temp = TempDir::new("single");
            fs::write(temp.path().join("N.AppImage"), "old").unwrap();
            fs::write(temp.path().join("download"), "new").unwrap();
            let (sha256, size) = sha256_file(&temp.path().join("download")).unwrap();
            let expected = ArtifactRef {
                url: "u".into(),
                sha256,
                size,
            };
            Self { temp, expected }
        }
        fn target(&self) -> PathBuf {
            self.temp.path().join("N.AppImage")
        }
        fn read(&self) -> String {
            fs::read_to_string(self.target()).unwrap()
        }
        fn replace(&self, test: &mut dyn FnMut(&Path) -> Result<()>) -> Result<()> {
            let artifact = self.temp.path().join("download");
            replace(&self.target(), &artifact, &self.expected, test)
        }
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.temp.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    #[test]
    fn a07_replaced_in_place_tested_first_and_back() {
        let files = Files::new();
        files
            .replace(&mut |new| {
                assert_eq!(fs::read_to_string(new).unwrap(), "new");
                assert_eq!(files.read(), "old", "nothing changed before the test");
                Ok(())
            })
            .unwrap();
        assert_eq!(files.read(), "new");
        let mode = fs::metadata(files.target()).unwrap().permissions().mode();
        assert_eq!(mode & 0o100, 0o100, "it can run");
        rollback(&files.target()).unwrap();
        assert_eq!(files.read(), "old");
        assert_eq!(
            rollback(&files.target()).unwrap_err().code,
            "ROLLBACK_UNAVAILABLE"
        );
    }

    #[test]
    fn a10_a_failure_leaves_the_old_file_alone() {
        let files = Files::new();
        let failed = files.replace(&mut |_| Err(UpdateError::new("X", "")));
        assert_eq!(failed.unwrap_err().code, "X");
        fs::write(files.temp.path().join("download"), "bad").unwrap();
        let altered = files.replace(&mut |_| Ok(()));
        assert_eq!(altered.unwrap_err().code, "ARTIFACT_HASH_MISMATCH");
        assert_eq!(files.read(), "old");
        assert_eq!(files.names(), ["N.AppImage", "download"]);
    }
}
