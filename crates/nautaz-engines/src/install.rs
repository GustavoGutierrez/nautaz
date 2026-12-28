//! Transactional install from local files, rollback and removal (Unix).
//!
//! The signed descriptor names a runtime and an adapter by content. A component that is
//! already installed is hashed again against that list and used where it is; only the others
//! are read from their archives: size and hash, then extraction into a private staging folder
//! on the same volume with every file checked again. Then the health check of that exact pair,
//! then activation. The last step, replacing `registry.json`, is the only one that changes
//! what runs: a failure or a cut anywhere leaves the previous pair active, and whatever stayed
//! behind is swept by the next install, rollback or removal.

use crate::descriptor::{
    self, Archive, ArchiveFormat, Component, DESCRIPTOR_FILE, Descriptor, ENVELOPE_FILE, Execution,
    FileEntry, MAX_ENVELOPE_BYTES, Role, Verified, ancestors, is_component_id, is_name,
    is_safe_path,
};
use crate::registry::{BuildRecord, Registry};
use crate::select::{BuildState, compatibility};
use crate::store::{self, Store, create_private, io_error};
use crate::{EngineError, Host, Result, files};
use ed25519_dalek::VerifyingKey;
use nautaz_protocol::EngineIdentity;
use nautaz_update::artifact::hex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Waiting,
    Verifying,
    Extracting,
    Testing,
    Activating,
    /// The pair is in its final folders but the registry does not name it yet.
    Registering,
    Cleaning,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Verifying => "verifying",
            Self::Extracting => "extracting",
            Self::Testing => "testing",
            Self::Activating => "activating",
            Self::Registering => "registering",
            Self::Cleaning => "cleaning",
        }
    }
}

/// What the health check runs: the exact pair about to be active.
#[derive(Debug, Clone)]
pub struct HealthTarget {
    /// What the engine has to say of itself.
    pub engine: EngineIdentity,
    pub execution: Execution,
    pub entrypoint: PathBuf,
    /// Folder of the runtime libraries.
    pub runtime: PathBuf,
    /// Disposable folder for the profile and outputs; deleted afterwards.
    pub work: PathBuf,
}

pub struct Environment<'a> {
    pub host: &'a Host,
    pub health: &'a dyn Fn(&HealthTarget) -> Result<()>,
    /// Bytes this user can still write at a path.
    pub free_bytes: &'a dyn Fn(&Path) -> Option<u64>,
    pub progress: &'a mut dyn FnMut(Phase, &str),
    /// Unix seconds.
    pub now: u64,
}

/// A package whose signature and compatibility were checked; its archives are not read yet.
#[derive(Debug, Clone)]
pub struct Package {
    /// Folder of the signed descriptor, where the archives are looked for.
    pub dir: PathBuf,
    pub verified: Verified,
    pub envelope: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Installed,
    /// The same build was installed and intact but not active.
    Activated,
    AlreadyInstalled,
    RolledBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentReport {
    pub role: Role,
    pub id: String,
    pub size_bytes: u64,
    /// It was already installed: its archive was not read nor its files written.
    pub reused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallReport {
    pub outcome: Outcome,
    pub engine: String,
    pub build_id: String,
    pub version: String,
    pub dir: String,
    pub previous: Option<String>,
    /// Runtime, then adapter.
    pub components: Vec<ComponentReport>,
    /// Older builds deleted (only the active and the previous one are kept).
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveReport {
    pub engine: String,
    pub removed: Vec<String>,
    pub freed_bytes: u64,
    /// Build that is active now, if any is left.
    pub active: Option<String>,
}

/// Checks the signed descriptor and that this base can run the build.
pub fn inspect(envelope: &Path, keys: &[VerifyingKey], host: &Host) -> Result<Package> {
    let unsigned = |why: String| {
        EngineError::new(
            "ENGINE_SIGNATURE_INVALID",
            format!("no signed descriptor at {}: {why}", envelope.display()),
        )
    };
    let mut bytes = Vec::new();
    File::open(envelope)
        .and_then(|file| file.take(MAX_ENVELOPE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| unsigned(error.to_string()))?;
    if bytes.len() as u64 > MAX_ENVELOPE_BYTES {
        return Err(unsigned("the file is too big to be one".into()));
    }
    let verified = descriptor::verify(&bytes, keys)?;
    match compatibility(&verified.descriptor, host) {
        BuildState::Ready => Ok(Package {
            dir: envelope.parent().unwrap_or(Path::new("")).to_path_buf(),
            verified,
            envelope: bytes,
        }),
        state => Err(state.error(&verified.descriptor.engine, &verified.descriptor.build_id)),
    }
}

/// What installing would take from the archives, for the question to the user: cheap checks
/// only. Fails if an archive that is needed is not there.
pub fn plan(store: Option<&Store>, package: &Package) -> Result<Vec<ComponentReport>> {
    Role::ALL
        .into_iter()
        .map(|role| {
            let component = package.verified.descriptor.component(role);
            let missing = match store {
                Some(store) => store.check_sizes(component).err(),
                None => Some(EngineError::new("ENGINE_INCOMPLETE", "")),
            };
            if missing.is_some() {
                let registry = store.map(Store::registry).transpose()?;
                archive_of(package, component, registry.as_ref(), false)?;
            }
            Ok(report(component, missing.is_none()))
        })
        .collect()
}

fn report(component: &Component, reused: bool) -> ComponentReport {
    ComponentReport {
        role: component.role,
        id: component.id(),
        size_bytes: component.expanded_bytes(),
        reused,
    }
}

/// Path of the archive of a component that is not usable as installed.
fn archive_of(
    package: &Package,
    component: &Component,
    registry: Option<&Registry>,
    damaged: bool,
) -> Result<PathBuf> {
    let descriptor = &package.verified.descriptor;
    let path = package.dir.join(&component.archive.file);
    match fs::metadata(&path) {
        Err(error)
            if error.kind() == io::ErrorKind::NotFound && component.role == Role::Runtime => {}
        Err(error) => return Err(unreadable(&path, error)),
        Ok(_) => return Ok(path),
    }
    let prefix = format!("{}-", Role::Runtime.as_str());
    let others: Vec<&str> = registry
        .and_then(|registry| registry.engines.get(&descriptor.engine))
        .into_iter()
        .flat_map(|entry| entry.builds.values())
        .flat_map(|build| &build.components)
        .filter(|id| id.starts_with(&prefix))
        .map(String::as_str)
        .collect();
    let state = match (damaged, others.first()) {
        (true, _) => "the installed copy is damaged".into(),
        (false, Some(other)) => format!("the installed one is {other}, with other content"),
        (false, None) => "it is not installed".into(),
    };
    Err(EngineError::new(
        "ENGINE_RUNTIME_MISSING",
        format!(
            "this adapter needs the {} runtime {} ({}) and {state}. Put {} ({} bytes) in {} and repeat",
            descriptor.engine,
            descriptor.version,
            component.id(),
            component.archive.file,
            component.archive.size,
            package.dir.display()
        ),
    ))
}

pub fn install(
    store: &Store,
    package: &Package,
    env: &mut Environment<'_>,
) -> Result<InstallReport> {
    let descriptor = &package.verified.descriptor;
    let (engine, build) = (descriptor.engine.as_str(), descriptor.build_id.as_str());
    let _lock = lock(store, env)?;
    let mut registry = store.registry()?;
    sweep(store, &registry);

    (env.progress)(Phase::Verifying, "verifying the package");
    let record = BuildRecord {
        platform: descriptor.platform.clone(),
        version: descriptor.version.clone(),
        nautaz_version: descriptor.nautaz_version.clone(),
        descriptor_sha256: hex(&Sha256::digest(&package.verified.payload)),
        key_id: package.verified.key_id.clone(),
        components: Role::ALL.map(|role| descriptor.component(role).id()).into(),
        size_bytes: descriptor.expanded_bytes(),
        installed_at: env.now,
        extra: Default::default(),
    };
    let dir = store.build_dir(engine, &descriptor.platform, build);
    let entry = registry.engines.get(engine);
    let active = entry.is_some_and(|entry| entry.active.as_deref() == Some(build));
    let kept = entry
        .and_then(|entry| entry.builds.get(build))
        .filter(|found| found.descriptor_sha256 == record.descriptor_sha256)
        .filter(|found| store.verify_pairing(&dir, found).is_ok())
        .cloned();
    let damage = Role::ALL.map(|role| store.verify_component(descriptor.component(role)).err());
    let components: Vec<ComponentReport> = Role::ALL
        .iter()
        .zip(&damage)
        .map(|(role, damage)| report(descriptor.component(*role), damage.is_none()))
        .collect();
    let intact = kept.is_some() && damage.iter().all(Option::is_none);
    let outcome = match (intact, active) {
        (true, true) => Outcome::AlreadyInstalled,
        (true, false) => Outcome::Activated,
        (false, _) => Outcome::Installed,
    };
    if outcome != Outcome::AlreadyInstalled {
        let missing = Role::ALL
            .iter()
            .zip(&damage)
            .filter(|(_, damage)| damage.is_some())
            .map(|(role, _)| descriptor.component(*role))
            .collect();
        let job = Job {
            store,
            package,
            registry: &registry,
            missing,
            dir: kept.is_none().then_some(&dir),
        };
        let staging = Staging::new(store)?;
        let placed = job.run(&staging, env);
        // On a cut this does not run: the next operation sweeps the folder.
        staging.discard();
        if placed.is_err() {
            sweep(store, &registry);
        }
        placed?;
        (env.progress)(Phase::Registering, "registering the build");
        registry.activate(engine, build, kept.unwrap_or(record));
        registry.save(&store.registry_path())?;
    }
    (env.progress)(Phase::Cleaning, "removing older builds");
    let removed = prune(store, &mut registry, engine)?;
    Ok(InstallReport {
        outcome,
        engine: engine.into(),
        build_id: build.into(),
        version: descriptor.version.clone(),
        dir: dir.display().to_string(),
        previous: registry.engines[engine].previous.clone(),
        components,
        removed,
    })
}

/// Makes the previous pair active again, after checking and testing it like a new one. The
/// one that was active becomes the previous.
pub fn rollback(store: &Store, engine: &str, env: &mut Environment<'_>) -> Result<InstallReport> {
    let _lock = lock(store, env)?;
    let mut registry = store.registry()?;
    sweep(store, &registry);
    let entry = registry
        .engines
        .get(engine)
        .ok_or_else(|| not_installed(engine, None))?;
    let Some((build, record)) = entry
        .previous
        .as_ref()
        .and_then(|id| entry.builds.get_key_value(id))
        .map(|(id, record)| (id.clone(), record.clone()))
    else {
        return Err(EngineError::new(
            "ENGINE_NO_PREVIOUS",
            format!("there is no previous {engine} build to go back to"),
        ));
    };
    (env.progress)(Phase::Verifying, "verifying the previous build");
    let dir = store.build_dir(engine, &record.platform, &build);
    let descriptor = store.descriptor(&dir, &record)?;
    match compatibility(&descriptor, env.host) {
        BuildState::Ready => {}
        state => return Err(state.error(engine, &build)),
    }
    store.verify(&dir, &record)?;
    let staging = Staging::new(store)?;
    let launch = store.launch_paths(&descriptor);
    let tested = test_pair(&staging, &descriptor, launch, env);
    staging.discard();
    tested?;
    (env.progress)(Phase::Registering, "registering the build");
    registry.activate(engine, &build, record);
    registry.save(&store.registry_path())?;
    Ok(InstallReport {
        outcome: Outcome::RolledBack,
        engine: engine.into(),
        build_id: build,
        version: descriptor.version.clone(),
        dir: dir.display().to_string(),
        previous: registry.engines[engine].previous.clone(),
        components: Role::ALL
            .map(|role| report(descriptor.component(role), true))
            .into(),
        removed: Vec::new(),
    })
}

/// Spec 059 (A08): when an update prepared the engine of a newer Nautaz and then did not
/// finish, the active build is not this base's. Makes this base's build the active one again,
/// so the next install keeps it and deletes the other.
pub fn align(store: &Store, engine: &str, host: &Host) -> Result<bool> {
    let _lock = store.lock(&mut || ())?;
    let candidates = store.candidates(host)?;
    let ready = |active: bool| {
        candidates.iter().find(|c| {
            c.engine.as_str() == engine && c.active == active && c.state == BuildState::Ready
        })
    };
    let (None, Some(ours)) = (ready(true), ready(false)) else {
        return Ok(false);
    };
    let mut registry = store.registry()?;
    let record = registry.engines[engine].builds[&ours.build_id].clone();
    registry.activate(engine, &ours.build_id, record);
    registry.save(&store.registry_path())?;
    Ok(true)
}

fn lock(store: &Store, env: &mut Environment<'_>) -> Result<store::Lock> {
    store.lock(&mut || {
        (env.progress)(
            Phase::Waiting,
            "waiting for another install or removal to finish",
        )
    })
}

fn test_pair(
    staging: &Staging,
    descriptor: &Descriptor,
    (entrypoint, runtime): (PathBuf, PathBuf),
    env: &mut Environment<'_>,
) -> Result<()> {
    (env.progress)(Phase::Testing, "testing the engine");
    let work = staging.0.join("work");
    create_private(&work).map_err(|error| io_error("create", &work, error))?;
    (env.health)(&HealthTarget {
        engine: descriptor.identity(),
        execution: descriptor.execution,
        entrypoint,
        runtime,
        work,
    })
}

/// What an install has to add to the store.
struct Job<'a> {
    store: &'a Store,
    package: &'a Package,
    registry: &'a Registry,
    /// Components not installed, or damaged.
    missing: Vec<&'a Component>,
    /// The build's own folder, if it has to be written.
    dir: Option<&'a PathBuf>,
}

impl Job<'_> {
    /// Checks the archives, extracts them, tests the pair and moves it to its final folders.
    fn run(&self, staging: &Staging, env: &mut Environment<'_>) -> Result<()> {
        let descriptor = &self.package.verified.descriptor;
        let mut archives = Vec::new();
        for component in &self.missing {
            let installed = self.store.component_dir(&component.id());
            let damaged = fs::symlink_metadata(&installed).is_ok();
            let path = archive_of(self.package, component, Some(self.registry), damaged)?;
            // Known before the long part; checked again when replacing it.
            if damaged {
                free_to_replace(&installed, &component.id())?;
            }
            archives.push((component, open_archive(&path, &component.archive)?, path));
        }
        let needed: u64 = self.missing.iter().map(|part| part.expanded_bytes()).sum();
        if let Some(free) = (env.free_bytes)(&staging.0)
            && free < needed
        {
            return Err(EngineError::new(
                "ENGINE_DISK_FULL",
                format!(
                    "the engine needs {needed} bytes and {} has {free} free",
                    staging.0.display()
                ),
            ));
        }

        if !archives.is_empty() {
            (env.progress)(Phase::Extracting, "extracting");
        }
        for (component, mut archive, path) in archives {
            let folder = staging.0.join(component.id());
            archive.rewind().map_err(|error| unreadable(&path, error))?;
            extract(archive, component, &folder)?;
            // Sealed before anything runs from it: Chromium tries to create `extensions/`
            // next to its executable, and what is installed never changes.
            seal(&folder).map_err(|error| io_error("seal", &folder, error))?;
        }
        let at = |role: Role| {
            let id = descriptor.component(role).id();
            if self.missing.iter().any(|part| part.role == role) {
                staging.0.join(id)
            } else {
                self.store.component_dir(&id)
            }
        };
        test_pair(
            staging,
            descriptor,
            (
                at(Role::Adapter).join(&descriptor.entrypoint),
                at(Role::Runtime).join(&descriptor.library_dir),
            ),
            env,
        )?;

        (env.progress)(Phase::Activating, "activating");
        for component in &self.missing {
            let to = self.store.component_dir(&component.id());
            let what = component.id();
            place(&staging.0.join(&what), &to, &to, &what)?;
        }
        let Some(dir) = self.dir else { return Ok(()) };
        let build = staging.0.join("build");
        create_private(&build).map_err(|error| io_error("create", &build, error))?;
        let descriptor_file = build.join(DESCRIPTOR_FILE);
        write_new(&descriptor_file, &self.package.verified.payload, 0o444)?;
        write_new(&build.join(ENVELOPE_FILE), &self.package.envelope, 0o444)?;
        seal(&build).map_err(|error| io_error("seal", &build, error))?;
        let what = format!("{} {}", descriptor.engine, descriptor.build_id);
        place(&build, dir, &dir.join(DESCRIPTOR_FILE), &what)
    }
}

/// Moves a sealed folder out of staging to its final place. A damaged copy already there goes
/// to staging, if nothing is using it.
fn place(from: &Path, to: &Path, lock: &Path, what: &str) -> Result<()> {
    let parent = to.parent().unwrap_or(to);
    create_private(parent).map_err(|error| io_error("create", parent, error))?;
    if fs::symlink_metadata(to).is_ok() {
        let _lock = free_to_replace(lock, what)?;
        let mut replaced = from.as_os_str().to_os_string();
        replaced.push(".replaced");
        move_dir(to, Path::new(&replaced))?;
    }
    move_dir(from, to)?;
    set_mode(to, 0o555)?;
    files::sync_dir(parent).map_err(|error| io_error("sync", parent, error))
}

fn free_to_replace(lock: &Path, what: &str) -> Result<Option<store::Lock>> {
    // Without its descriptor nothing can be running a build through Nautaz.
    if fs::symlink_metadata(lock).is_err() {
        return Ok(None);
    }
    store::lock_exclusive(lock)?.map_or_else(|| Err(in_use(what)), |held| Ok(Some(held)))
}

/// Opens the archive once and checks its size and hash; the same handle is extracted.
fn open_archive(path: &Path, expected: &Archive) -> Result<File> {
    let mut file = File::open(path).map_err(|error| unreadable(path, error))?;
    let metadata = file.metadata().map_err(|error| unreadable(path, error))?;
    if !metadata.is_file() || metadata.len() != expected.size {
        return Err(EngineError::new(
            "ENGINE_HASH_MISMATCH",
            format!(
                "{} has {} bytes, its signed descriptor says {}",
                path.display(),
                metadata.len(),
                expected.size
            ),
        ));
    }
    let mut hasher = Sha256::new();
    copy(&mut file, &mut hasher).map_err(|error| unreadable(path, error))?;
    if hex(&hasher.finalize()) != expected.sha256 {
        return Err(EngineError::new(
            "ENGINE_HASH_MISMATCH",
            format!(
                "{} is not the file its signed descriptor names",
                path.display()
            ),
        ));
    }
    Ok(file)
}

/// The biggest xz dictionary accepted, the one of Mozilla's archives: it is held in memory.
const MAX_XZ_DICTIONARY: u32 = 64 << 20;

fn decompress<'a>(format: ArchiveFormat, archive: impl Read + 'a) -> Box<dyn Read + 'a> {
    match format {
        ArchiveFormat::TarGz => Box::new(flate2::read::GzDecoder::new(archive)),
        ArchiveFormat::TarXz => {
            // In KiB, with a little for the decoder itself.
            let memory = MAX_XZ_DICTIONARY / 1024 + 1024;
            Box::new(lzma_rust2::XzReader::new_mem_limit(archive, false, memory))
        }
    }
}

/// Writes exactly the listed files. Names, modes and sizes come from the signed descriptor;
/// the archive only brings bytes, and anything else in it is an error.
fn extract(archive: File, component: &Component, root: &Path) -> Result<()> {
    let invalid = |why: String| EngineError::new("ENGINE_PACKAGE_INVALID", why);
    let mut pending: BTreeMap<&str, &FileEntry> = component
        .files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    for file in &component.files {
        let path = root.join(&file.path);
        let parent = path.parent().unwrap_or(root);
        create_private(parent).map_err(|error| io_error("create", parent, error))?;
    }
    // Headers and padding on top of the content; a compression bomb stops here.
    let limit = component.expanded_bytes() + (1 << 20) + 4096 * component.files.len() as u64;
    let archive = io::BufReader::new(archive);
    let content = decompress(component.archive.format, archive).take(limit);
    let mut tar = tar::Archive::new(content);
    let broken = |error: io::Error| invalid(format!("archive: {error}"));
    for entry in tar.entries().map_err(broken)? {
        let mut entry = entry.map_err(broken)?;
        let raw = entry.path_bytes().into_owned();
        let name = String::from_utf8_lossy(&raw).into_owned();
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            let folder = name.strip_suffix('/').unwrap_or(&name);
            let known = |file: &FileEntry| ancestors(&file.path).any(|dir| dir == folder);
            if is_safe_path(folder) && component.files.iter().any(known) {
                continue;
            }
            return Err(invalid(format!("unexpected folder {name:?}")));
        }
        if !kind.is_file() {
            return Err(invalid(format!("{name:?} is a {kind:?}, not a file")));
        }
        let Some(file) = pending.remove(name.as_str()) else {
            return Err(invalid(format!("unexpected or repeated file {name:?}")));
        };
        if entry.size() != file.size {
            return Err(invalid(format!(
                "{name:?} has {} bytes, not {}",
                entry.size(),
                file.size
            )));
        }
        write_file(&mut entry, file, &root.join(&file.path))?;
    }
    match pending.keys().next() {
        Some(missing) => Err(invalid(format!("the archive lacks {missing:?}"))),
        None => Ok(()),
    }
}

fn write_file(entry: &mut impl Read, file: &FileEntry, path: &Path) -> Result<()> {
    let mode = if file.executable { 0o555 } else { 0o444 };
    let mut out = Hashed {
        file: create_new(path, mode)?,
        hasher: Sha256::new(),
    };
    copy(entry, &mut out).map_err(|error| io_error("write", path, error))?;
    if hex(&out.hasher.finalize()) != file.sha256 {
        return Err(EngineError::new(
            "ENGINE_HASH_MISMATCH",
            format!("{:?} is not the file the descriptor lists", file.path),
        ));
    }
    out.file
        .sync_all()
        .map_err(|error| io_error("write", path, error))
}

struct Hashed {
    file: File,
    hasher: Sha256,
}

impl Write for Hashed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// `io::copy` with a buffer that suits files of hundreds of megabytes.
fn copy(from: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => to.write_all(&buffer[..read])?,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

fn create_new(path: &Path, mode: u32) -> Result<File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .map_err(|error| io_error("create", path, error))
}

fn write_new(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let mut file = create_new(path, mode)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| io_error("write", path, error))
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    fs::set_permissions(path, Permissions::from_mode(mode))
        .map_err(|error| io_error("chmod", path, error))
}

/// Read-only folders, so no process of this user adds or replaces a file by accident.
fn seal(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            seal(&entry.path())?;
        }
    }
    fs::set_permissions(dir, Permissions::from_mode(0o555))?;
    files::sync_dir(dir)
}

/// Renames a sealed folder: changing its parent needs write permission on itself.
fn move_dir(from: &Path, to: &Path) -> Result<()> {
    set_mode(from, 0o755)?;
    fs::rename(from, to).map_err(|error| io_error("move", from, error))
}

/// `<root>/.staging/<job>`, on the same volume as the builds.
struct Staging(PathBuf);

impl Staging {
    fn new(store: &Store) -> Result<Self> {
        let dir = store
            .root()
            .join(".staging")
            .join(std::process::id().to_string());
        create_private(&dir).map_err(|error| io_error("create", &dir, error))?;
        Ok(Self(dir))
    }

    fn discard(&self) {
        let _ = remove_tree(&self.0);
    }
}

/// Deletes what an interrupted operation left: staging folders, builds that never reached the
/// registry (or had just left it) and components no build needs. Best effort, under the
/// management lock; whatever is still running stays until a later operation.
/// Returns the bytes of the components deleted.
fn sweep(store: &Store, registry: &Registry) -> u64 {
    let folders = |dir: &Path| -> Vec<PathBuf> {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect()
    };
    let name = |dir: &Path| {
        dir.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    for staging in folders(&store.root().join(".staging")) {
        let _ = remove_tree(&staging);
    }
    for engine in nautaz_protocol::EngineName::ALL {
        let known = registry.engines.get(engine.as_str());
        for build in folders(&store.root().join(engine.as_str()))
            .iter()
            .flat_map(|platform| folders(platform))
        {
            let registered = known.is_some_and(|entry| entry.builds.contains_key(&name(&build)));
            if !registered
                && let Ok(Some(_lock)) = store::lock_exclusive(&build.join(DESCRIPTOR_FILE))
            {
                let _ = remove_tree(&build);
            }
        }
    }
    let mut freed = 0;
    for component in folders(&store.components_dir()) {
        let id = name(&component);
        if is_component_id(&id)
            && !registry.needs(&id)
            && let Ok(Some(_lock)) = store::lock_exclusive(&component)
        {
            let bytes = tree_bytes(&component);
            if remove_tree(&component).is_ok() {
                freed += bytes;
            }
        }
    }
    freed
}

fn tree_bytes(dir: &Path) -> u64 {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .map(|(path, metadata)| match metadata.is_dir() {
            true => tree_bytes(&path),
            false => metadata.len(),
        })
        .sum()
}

/// Deletes the builds that are neither active nor previous, except those still running, and
/// then the components nobody needs any more.
fn prune(store: &Store, registry: &mut Registry, engine: &str) -> Result<Vec<String>> {
    let mut removed = Vec::new();
    for build in registry.superseded(engine) {
        let platform = &registry.engines[engine].builds[&build].platform;
        let dir = store.build_dir(engine, platform, &build);
        // The lock need not last: once forgotten nobody starts it, and `sweep` takes it again.
        if !matches!(store::lock_exclusive(&dir.join(DESCRIPTOR_FILE)), Ok(None)) {
            registry.forget(engine, &build);
            removed.push(build);
        }
    }
    if !removed.is_empty() {
        registry.save(&store.registry_path())?;
    }
    sweep(store, registry);
    Ok(removed)
}

fn in_use(what: &str) -> EngineError {
    EngineError::new(
        "ENGINE_IN_USE",
        format!("{what} is running; close that Nautaz first"),
    )
}

fn not_installed(engine: &str, build: Option<&str>) -> EngineError {
    let build = build.map_or_else(String::new, |build| format!(" {build}"));
    EngineError::new(
        nautaz_protocol::ENGINE_NOT_INSTALLED,
        format!("{engine}{build} is not installed"),
    )
}

fn unreadable(path: &Path, error: io::Error) -> EngineError {
    EngineError::new(
        "ENGINE_PACKAGE_UNREADABLE",
        format!("{}: {error}", path.display()),
    )
}

/// Removes one build, or all the builds of an engine, and the components no other build
/// needs. Nothing is removed if any of those builds is in use.
pub fn remove(
    store: &Store,
    engine: &str,
    build: Option<&str>,
    waiting: &mut dyn FnMut(),
) -> Result<RemoveReport> {
    let _lock = store.lock(waiting)?;
    let mut registry = store.registry()?;
    sweep(store, &registry);
    let builds: Vec<(String, BuildRecord)> = registry
        .engines
        .get(engine)
        .into_iter()
        .flat_map(|entry| &entry.builds)
        .filter(|(id, _)| build.is_none_or(|wanted| wanted == id.as_str()))
        .map(|(id, record)| (id.clone(), record.clone()))
        .collect();
    if builds.is_empty() {
        return Err(not_installed(engine, build));
    }
    let mut leases = Vec::new();
    let mut dirs = Vec::new();
    for (id, record) in &builds {
        // A registry edited by hand never makes this delete outside the store.
        if is_name(id) && is_name(&record.platform) {
            let dir = store.build_dir(engine, &record.platform, id);
            match store::lock_exclusive(&dir.join(DESCRIPTOR_FILE)) {
                Ok(Some(lease)) => leases.push(lease),
                Ok(None) => return Err(in_use(&format!("{engine} {id}"))),
                Err(_) => {}
            }
            dirs.push(dir);
        }
        registry.forget(engine, id);
    }
    // From here on nothing can choose them; a cut leaves folders for the next sweep.
    registry.save(&store.registry_path())?;
    for dir in dirs {
        match remove_tree(&dir) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(io_error("delete", &dir, error));
            }
            _ => {}
        }
    }
    let freed_bytes = sweep(store, &registry);
    Ok(RemoveReport {
        engine: engine.into(),
        freed_bytes,
        removed: builds.into_iter().map(|(id, _)| id).collect(),
        active: registry
            .engines
            .get(engine)
            .and_then(|entry| entry.active.clone()),
    })
}

/// Deletes a folder whose directories may be read-only. Never follows links.
pub fn remove_tree(path: &Path) -> std::io::Result<()> {
    fn unseal(dir: &Path) -> io::Result<()> {
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                unseal(&entry.path())?;
            }
        }
        Ok(())
    }
    if fs::symlink_metadata(path)?.is_dir() {
        unseal(path)?;
    }
    fs::remove_dir_all(path)
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
