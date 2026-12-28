//! Spec 059 (A09): the private folder of the downloads.

use super::{Progress, Step, cut};
use nautaz_runtime::file_lock::FileLock;
use nautaz_update::artifact::verify_artifact;
use nautaz_update::fetch::Fetch;
use nautaz_update::release::RemoteFile;
use nautaz_update::{Result, UpdateError};
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn io(what: &str, path: &Path, error: std::io::Error) -> UpdateError {
    UpdateError::new("UPDATE_IO", format!("{what} {}: {error}", path.display()))
}

/// Whether this user can create files there.
pub fn writable(dir: &Path) -> bool {
    std::ffi::CString::new(dir.as_os_str().as_bytes())
        // SAFETY: `path` is a valid C string.
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) } == 0)
}

/// Creates the folder if needed; it has to be a real one, of this user and of nobody else.
fn private(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|error| io("create", dir, error))?;
    let found = fs::symlink_metadata(dir).map_err(|error| io("stat", dir, error))?;
    // SAFETY: plain syscall without arguments.
    let me = unsafe { libc::geteuid() };
    if !found.is_dir() || found.uid() != me {
        return Err(UpdateError::new(
            "UPDATE_IO",
            format!("{} is not a folder of this user", dir.display()),
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        .map_err(|error| io("chmod", dir, error))
}

/// One download or install at a time; the lock goes away with the process.
pub struct Downloads {
    dir: PathBuf,
    _lock: FileLock,
}

impl Downloads {
    /// The folder of `version`. What other versions left is deleted.
    pub fn open(cache: Option<&Path>, version: &str) -> Result<Self> {
        let cache = cache.ok_or_else(|| {
            UpdateError::new("UPDATE_IO", "no folder for the downloads: set HOME")
        })?;
        private(cache)?;
        let path = cache.join(".lock");
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|error| io("open", &path, error))?;
        let lock = FileLock::try_new(lock).ok().flatten().ok_or_else(|| {
            UpdateError::new("UPDATE_BUSY", "another update of this user is in progress")
        })?;
        for entry in fs::read_dir(cache).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && entry.file_name() != version {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        let dir = cache.join(version);
        private(&dir)?;
        Ok(Self { dir, _lock: lock })
    }

    pub fn folder(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, file: &RemoteFile) -> PathBuf {
        self.dir.join(&file.name)
    }

    fn ready(&self, file: &RemoteFile) -> bool {
        verify_artifact(&self.path(file), &file.artifact()).is_ok()
    }

    /// Downloads what is not here yet. A file counts only once its size and hash are right:
    /// one that was cut starts again, and the ones already complete are kept.
    pub fn get(
        &self,
        fetch: &dyn Fetch,
        files: &[&RemoteFile],
        installs: &[(&Path, u64)],
        cancel: &AtomicBool,
        progress: Progress<'_>,
    ) -> Result<()> {
        let total: u64 = files.iter().map(|file| file.size).sum();
        let missing: Vec<&&RemoteFile> = files.iter().filter(|file| !self.ready(file)).collect();
        let mut done = total - missing.iter().map(|file| file.size).sum::<u64>();
        let mut needs = vec![(self.dir.as_path(), total - done)];
        needs.extend(installs);
        room(&needs, &|path| nautaz_engines::cli::free_bytes(path))?;
        progress(Step::Downloading, done, total);
        for file in missing {
            let to = self.path(file);
            let mut part = to.clone().into_os_string();
            part.push(".part");
            let part = PathBuf::from(part);
            let _ = fs::remove_file(&part);
            let result = fetch
                .file(
                    file,
                    &part,
                    &mut |bytes| {
                        progress(Step::Downloading, done + bytes, total);
                        cut("downloading");
                    },
                    cancel,
                )
                .and_then(|()| verify_artifact(&part, &file.artifact()))
                .and_then(|()| fs::rename(&part, &to).map_err(|error| io("rename", &part, error)));
            if let Err(error) = result {
                let _ = fs::remove_file(&part);
                return Err(error);
            }
            done += file.size;
        }
        progress(Step::Verifying, 0, 0);
        cut("verifying");
        Ok(())
    }

    /// The files of a verified Debian package, in this private folder. Nothing of it runs here.
    pub fn unpack(&self, package: &Path) -> Result<PathBuf> {
        let to = self.dir.join("package");
        let _ = fs::remove_dir_all(&to);
        let done = std::process::Command::new("/usr/bin/dpkg-deb")
            .arg("--extract")
            .args([package, &to])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|error| io("unpack", package, error))?;
        if done.status.success() {
            return Ok(to);
        }
        let why = String::from_utf8_lossy(&done.stderr);
        Err(UpdateError::new(
            "UPDATE_PACKAGE_FAILED",
            format!("unpack {}: {}", package.display(), why.trim()),
        ))
    }

    /// The update is installed: nothing here is needed any more.
    pub fn discard(self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Whether everything fits before downloading the first byte; folders on one volume share it.
pub fn room(needs: &[(&Path, u64)], free: &dyn Fn(&Path) -> Option<u64>) -> Result<()> {
    let mut volumes: Vec<(u64, PathBuf, u64)> = Vec::new();
    for (path, bytes) in needs {
        let Some((dir, found)) = path
            .ancestors()
            .find_map(|dir| fs::metadata(dir).ok().map(|found| (dir, found)))
        else {
            continue;
        };
        match volumes
            .iter_mut()
            .find(|(device, ..)| *device == found.dev())
        {
            Some((_, _, sum)) => *sum += bytes,
            None => volumes.push((found.dev(), dir.into(), *bytes)),
        }
    }
    for (_, dir, bytes) in volumes {
        if let Some(free) = free(&dir)
            && free < bytes
        {
            return Err(UpdateError::new(
                "UPDATE_DISK_FULL",
                format!(
                    "the update needs {} and {} has {} free",
                    nautaz_engines::cli::size(bytes),
                    dir.display(),
                    nautaz_engines::cli::size(free)
                ),
            ));
        }
    }
    Ok(())
}
