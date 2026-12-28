//! The engines folder (Unix).
//!
//! ```text
//! <root>/registry.json                       installed builds (see [`crate::registry`])
//! <root>/.lock                               one install/remove at a time (flock)
//! <root>/.staging/<job>/                     extraction and health check
//! <root>/components/<role>-<content>/        a runtime or an adapter, stored once
//! <root>/<engine>/<platform>/<buildId>/      a build: which pair of components it is
//! <root>/<engine>/<platform>/<buildId>/engine.json          the signed descriptor bytes
//! <root>/<engine>/<platform>/<buildId>/engine.signed.json   its envelope
//! ```
//!
//! Components and builds are read-only once installed. A running engine holds a shared
//! `flock` on its `engine.json` and on both component folders; deleting any of them takes the
//! exclusive one. The kernel drops the locks with the process, however it ends.

use crate::descriptor::{Component, DESCRIPTOR_FILE, Descriptor, ENVELOPE_FILE, Role, is_name};
use crate::registry::{BuildRecord, REGISTRY_FILE, Registry};
use crate::select::{BuildState, Candidate, compatibility};
use crate::{EngineError, Host, Result};
use nautaz_protocol::EngineName;
use nautaz_update::artifact::{hex, sha256_file};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{File, Metadata};
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const ENV_DIR: &str = "NAUTAZ_ENGINES_DIR";

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

/// `NAUTAZ_ENGINES_DIR`, `$XDG_DATA_HOME/nautaz/engines` or `~/.local/share/nautaz/engines`.
pub fn default_root(get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|value| !value.trim().is_empty());
    if let Some(dir) = non_empty(ENV_DIR) {
        return Some(PathBuf::from(dir));
    }
    let data = non_empty("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| non_empty("HOME").map(|home| PathBuf::from(home).join(".local/share")))?;
    Some(data.join("nautaz").join("engines"))
}

impl Store {
    /// The existing folder after checking who can write to it; `None` if there is none.
    pub fn open(root: &Path) -> Result<Option<Self>> {
        let root = match root.canonicalize() {
            Ok(root) => root,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error("open", root, error)),
        };
        check_loader_path(&root)?;
        let insecure = |path: &Path, why: &str| {
            Err(EngineError::new(
                "ENGINES_DIR_INSECURE",
                format!("{}: {why}", path.display()),
            ))
        };
        let metadata = stat(&root)?;
        if !metadata.is_dir() {
            return insecure(&root, "it is not a folder");
        }
        if !owned_by_us_or_root(&metadata) {
            return insecure(&root, "it belongs to another user");
        }
        if metadata.mode() & 0o022 != 0 {
            return insecure(&root, "other users can write to it (chmod go-w)");
        }
        // Whoever can rename a folder above can replace everything below it.
        for parent in root.ancestors().skip(1) {
            let metadata = stat(parent)?;
            let sticky = metadata.mode() & 0o1000 != 0;
            if metadata.mode() & 0o002 != 0 && !sticky {
                return insecure(parent, "anyone can write to this parent folder (chmod o-w)");
            }
            if !owned_by_us_or_root(&metadata) {
                return insecure(parent, "this parent folder belongs to another user");
            }
        }
        Ok(Some(Self { root }))
    }

    /// [`Store::open`], creating the folder (0700) first.
    pub fn create(root: &Path) -> Result<Self> {
        check_loader_path(root)?;
        create_private(root).map_err(|error| io_error("create", root, error))?;
        let store = Self::open(root)?
            .ok_or_else(|| EngineError::new("ENGINE_IO", "the engines folder disappeared"))?;
        if stat(&store.root)?.uid() != effective_uid() {
            return Err(EngineError::new(
                "ENGINES_DIR_READ_ONLY",
                format!(
                    "{} belongs to the system; set {ENV_DIR} to a folder of yours",
                    store.root.display()
                ),
            ));
        }
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn registry_path(&self) -> PathBuf {
        self.root.join(REGISTRY_FILE)
    }

    pub fn registry(&self) -> Result<Registry> {
        Registry::load(&self.registry_path())
    }

    pub fn build_dir(&self, engine: &str, platform: &str, build: &str) -> PathBuf {
        self.root.join(engine).join(platform).join(build)
    }

    /// `id` is [`Component::id`].
    pub fn component_dir(&self, id: &str) -> PathBuf {
        self.components_dir().join(id)
    }

    pub fn components_dir(&self) -> PathBuf {
        self.root.join("components")
    }

    /// The executable and the folder of its libraries.
    pub fn launch_paths(&self, descriptor: &Descriptor) -> (PathBuf, PathBuf) {
        let dir = |role| self.component_dir(&descriptor.component(role).id());
        (
            dir(Role::Adapter).join(&descriptor.entrypoint),
            dir(Role::Runtime).join(&descriptor.library_dir),
        )
    }

    /// Every registered build of an engine this version knows, with its cheap state (sizes,
    /// not hashes).
    pub fn candidates(&self, host: &Host) -> Result<Vec<Candidate>> {
        let mut found = Vec::new();
        for (name, engine) in &self.registry()?.engines {
            let Some(engine_name) = EngineName::parse(name) else {
                continue;
            };
            for (build, record) in &engine.builds {
                let (modes, state) = self.inspect(name, build, record, host);
                found.push(Candidate {
                    engine: engine_name,
                    build_id: build.clone(),
                    active: engine.active.as_deref() == Some(build),
                    modes,
                    state,
                });
            }
        }
        Ok(found)
    }

    fn inspect(
        &self,
        engine: &str,
        build: &str,
        record: &BuildRecord,
        host: &Host,
    ) -> (Vec<crate::Mode>, BuildState) {
        let incomplete = |error: EngineError| BuildState::Incomplete {
            reason: error.message,
        };
        if !is_name(build) || !is_name(&record.platform) {
            let error = damaged("the registry names an invalid folder");
            return (Vec::new(), incomplete(error));
        }
        let dir = self.build_dir(engine, &record.platform, build);
        match self.descriptor(&dir, record) {
            Ok(descriptor) => {
                let sizes = |role| self.check_sizes(descriptor.component(role));
                let state = match compatibility(&descriptor, host) {
                    BuildState::Ready => match Role::ALL.into_iter().try_for_each(sizes) {
                        Ok(()) => BuildState::Ready,
                        Err(error) => incomplete(error),
                    },
                    BuildState::VersionMismatch {
                        installed,
                        required,
                        ..
                    } => BuildState::VersionMismatch {
                        installed,
                        required,
                        adapter_only: descriptor.version == host.chromium_version
                            && sizes(Role::Runtime).is_ok(),
                    },
                    other => other,
                };
                (descriptor.modes, state)
            }
            Err(error) => (Vec::new(), incomplete(error)),
        }
    }

    /// The descriptor of an installed build, only if it is the one that was verified.
    pub fn descriptor(&self, dir: &Path, record: &BuildRecord) -> Result<Descriptor> {
        let path = dir.join(DESCRIPTOR_FILE);
        let bytes = std::fs::read(&path)
            .map_err(|error| damaged(format!("{}: {error}", path.display())))?;
        if hex(&Sha256::digest(&bytes)) != record.descriptor_sha256 {
            return Err(changed(format!(
                "{} is not the descriptor that was verified",
                path.display()
            )));
        }
        Descriptor::parse(&bytes)
    }

    /// Hashes every file of a build and looks for files that should not be there.
    pub fn verify(&self, dir: &Path, record: &BuildRecord) -> Result<Descriptor> {
        let descriptor = self.verify_pairing(dir, record)?;
        for component in &descriptor.components {
            self.verify_component(component)?;
        }
        Ok(descriptor)
    }

    /// The build's own folder: the descriptor that was verified and nothing foreign.
    pub fn verify_pairing(&self, dir: &Path, record: &BuildRecord) -> Result<Descriptor> {
        let descriptor = self.descriptor(dir, record)?;
        only_these(
            dir,
            &[DESCRIPTOR_FILE, ENVELOPE_FILE]
                .map(|name| dir.join(name))
                .into(),
        )?;
        Ok(descriptor)
    }

    /// Every file of an installed component against a signed list, and nothing else there.
    pub fn verify_component(&self, component: &Component) -> Result<()> {
        self.check_sizes(component)?;
        let dir = self.component_dir(&component.id());
        let mut expected = BTreeSet::new();
        for file in &component.files {
            let path = dir.join(&file.path);
            let (sha256, _) = sha256_file(&path).map_err(|error| damaged(error.message))?;
            if sha256 != file.sha256 {
                return Err(changed(format!("{} was modified", path.display())));
            }
            expected.insert(path);
        }
        only_these(&dir, &expected)
    }

    /// Whether an installed component is as it was signed. It hashes every file; one that no
    /// installed build names is only looked for.
    pub fn component_intact(&self, id: &str) -> bool {
        let Ok(registry) = self.registry() else {
            return false;
        };
        let listed = registry.engines.iter().find_map(|(engine, entry)| {
            entry.builds.iter().find_map(|(build, record)| {
                let dir = self.build_dir(engine, &record.platform, build);
                let descriptor = self.descriptor(&dir, record).ok()?;
                descriptor.components.into_iter().find(|c| c.id() == id)
            })
        });
        match listed {
            Some(component) => self.verify_component(&component).is_ok(),
            None => self.component_dir(id).is_dir(),
        }
    }

    /// Every listed file is there, regular and of its size. Cheap: runs at each start.
    pub fn check_sizes(&self, component: &Component) -> Result<()> {
        let dir = self.component_dir(&component.id());
        for file in &component.files {
            let path = dir.join(&file.path);
            let metadata = std::fs::symlink_metadata(&path)
                .map_err(|error| damaged(format!("{}: {error}", path.display())))?;
            if !metadata.is_file() || metadata.len() != file.size {
                return Err(damaged(format!(
                    "{} is not the file of {} bytes it should be",
                    path.display(),
                    file.size
                )));
            }
            if file.executable && metadata.permissions().mode() & 0o100 == 0 {
                return Err(damaged(format!("{} is not executable", path.display())));
            }
        }
        Ok(())
    }

    /// What a running engine holds: its build and both components. `None` while any of them
    /// is being removed or replaced.
    pub fn lease(&self, dir: &Path, descriptor: &Descriptor) -> Result<Option<Lease>> {
        let mut paths = vec![dir.join(DESCRIPTOR_FILE)];
        paths.extend(
            descriptor
                .components
                .iter()
                .map(|part| self.component_dir(&part.id())),
        );
        let locks = paths.iter().map(|path| lock_shared(path));
        let locks: Option<Vec<Lock>> = locks.collect::<Result<_>>()?;
        Ok(locks.map(Lease))
    }

    /// Waits for the management lock: one install or remove at a time.
    pub fn lock(&self, waiting: &mut dyn FnMut()) -> Result<Lock> {
        let path = self.root.join(".lock");
        let failed = |error| io_error("lock", &path, error);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(failed)?;
        if !flock(&file, libc::LOCK_EX | libc::LOCK_NB).map_err(failed)? {
            waiting();
            flock(&file, libc::LOCK_EX).map_err(failed)?;
        }
        Ok(Lock(file))
    }
}

/// A `flock` released on drop. Closing the descriptor is not enough: a child process between
/// `fork` and `exec` has a copy, which would keep it locked until it runs its program
/// (spec 058, C1). `execve` drops nothing, so a lease handed over to the engine stays.
#[derive(Debug)]
pub struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = flock(&self.0, libc::LOCK_UN);
    }
}

/// Shared locks that keep a build and its components from being deleted.
#[derive(Debug)]
pub struct Lease(Vec<Lock>);

impl Lease {
    pub fn fds(&self) -> Vec<RawFd> {
        self.0.iter().map(|lock| lock.0.as_raw_fd()).collect()
    }
}

/// `None` while someone holds the exclusive lock.
pub fn lock_shared(path: &Path) -> Result<Option<Lock>> {
    lock_path(path, libc::LOCK_SH)
}

/// The lock needed to delete `path`; `None` while an engine is using it.
pub fn lock_exclusive(path: &Path) -> Result<Option<Lock>> {
    lock_path(path, libc::LOCK_EX)
}

fn lock_path(path: &Path, operation: libc::c_int) -> Result<Option<Lock>> {
    let failed = |error| io_error("lock", path, error);
    let file = File::open(path).map_err(failed)?;
    if !flock(&file, operation | libc::LOCK_NB).map_err(failed)? {
        return Ok(None);
    }
    let lock = Lock(file);
    // Replaced between opening and locking it: the lock is on what is no longer there.
    let (locked, current) = (lock.0.metadata().map_err(failed)?, stat(path)?);
    let same = (locked.dev(), locked.ino()) == (current.dev(), current.ino());
    Ok(same.then_some(lock))
}

/// `false` when `LOCK_NB` found the lock taken.
fn flock(file: &File, operation: libc::c_int) -> io::Result<bool> {
    loop {
        // SAFETY: plain syscall on a descriptor that `file` keeps open.
        if unsafe { libc::flock(file.as_raw_fd(), operation) } == 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EINTR) => {}
            Some(libc::EWOULDBLOCK) => return Ok(false),
            _ => return Err(error),
        }
    }
}

/// Fails on any file or folder under `dir` that is not one of `expected` or on its way.
fn only_these(dir: &Path, expected: &BTreeSet<PathBuf>) -> Result<()> {
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let entries =
            std::fs::read_dir(&folder).map_err(|error| io_error("read", &folder, error))?;
        for entry in entries {
            let entry = entry.map_err(|error| io_error("read", &folder, error))?;
            let path = entry.path();
            let inside = |file: &PathBuf| file.starts_with(&path);
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && expected.iter().any(inside) {
                pending.push(path);
            } else if !expected.contains(&path) {
                return Err(changed(format!(
                    "{} is not part of the package",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn create_private(dir: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

/// The loader splits `LD_LIBRARY_PATH` at these.
fn check_loader_path(root: &Path) -> Result<()> {
    if root.to_string_lossy().contains([':', ';']) {
        return Err(EngineError::new(
            "INVALID_ARGUMENT",
            format!(
                "the engines folder cannot have ':' or ';' in its path: {}",
                root.display()
            ),
        ));
    }
    Ok(())
}

fn effective_uid() -> u32 {
    // SAFETY: always succeeds, touches no memory.
    unsafe { libc::geteuid() }
}

fn owned_by_us_or_root(metadata: &Metadata) -> bool {
    [0, effective_uid()].contains(&metadata.uid())
}

fn stat(path: &Path) -> Result<Metadata> {
    std::fs::metadata(path).map_err(|error| io_error("stat", path, error))
}

pub(crate) fn io_error(action: &str, path: &Path, error: io::Error) -> EngineError {
    let code = match error.raw_os_error() {
        Some(libc::ENOSPC | libc::EDQUOT) => "ENGINE_DISK_FULL",
        _ => "ENGINE_IO",
    };
    EngineError::new(code, format!("{action} {}: {error}", path.display()))
}

fn damaged(why: impl Into<String>) -> EngineError {
    EngineError::new("ENGINE_INCOMPLETE", why)
}

fn changed(why: impl Into<String>) -> EngineError {
    EngineError::new("ENGINE_HASH_MISMATCH", why)
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
