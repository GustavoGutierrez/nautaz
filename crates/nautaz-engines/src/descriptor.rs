//! `nautaz.engine/v1`: one build of an engine, as the exact pair of components that forms it,
//! and its signed envelope.
//!
//! The **runtime** is the browser's own files and changes only with the browser; the
//! **adapter** is the Nautaz executable linked to it and changes with every Nautaz. Each has
//! its archive. One signature covers both lists of files, so an adapter runs with the runtime
//! it was built and signed for, by content, and never with another one of the same version.
//!
//! The envelope carries the exact descriptor bytes (as `nautaz update` does), under its own
//! signature domain. Nothing of a descriptor is interpreted before its signature verifies.

use crate::{EngineError, Mode, Result};
use ed25519_dalek::{SigningKey, VerifyingKey};
use nautaz_protocol::{EngineIdentity, EngineName};
use nautaz_update::envelope::{self, Envelope};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const SCHEMA: &str = "nautaz.engine/v1";
pub const ENVELOPE_SCHEMA: &str = "nautaz.engine.signed/v1";
/// Written by the installer into the build folder.
pub const DESCRIPTOR_FILE: &str = "engine.json";
pub const ENVELOPE_FILE: &str = "engine.signed.json";

pub const MAX_FILES: usize = 4096;
pub const MAX_EXPANDED_BYTES: u64 = 4 << 30;
pub const MAX_ARCHIVE_BYTES: u64 = 2 << 30;
/// A signed envelope is text of a few tens of KB; refuse to load anything huge.
pub const MAX_ENVELOPE_BYTES: u64 = 8 << 20;

/// Unknown fields are ignored: `contractVersion` says when they matter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Descriptor {
    pub schema: String,
    pub engine: String,
    /// Exact engine version (for Chromium, the `CEF_VERSION` string).
    pub version: String,
    /// The Nautaz whose core is inside the entrypoint.
    pub nautaz_version: String,
    /// Folder name in the store: names the engine version, its Nautaz and the content.
    pub build_id: String,
    /// What the engine itself says its build is (Firefox's `BuildID`), if that is not
    /// `build_id`: the executor has to greet with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_build: Option<String>,
    pub platform: String,
    /// Of the hand-off ([`crate::CONTRACT_VERSION`]) or of the executor messages
    /// ([`nautaz_protocol::EXECUTOR_CONTRACT`]), as `execution` says.
    pub contract_version: u32,
    #[serde(default)]
    pub execution: Execution,
    pub modes: Vec<Mode>,
    /// Executable, relative to the adapter's folder.
    pub entrypoint: String,
    /// Folder of the shared libraries, relative to the runtime's folder. An executor may
    /// take the runtime's folder itself, `.`.
    pub library_dir: String,
    /// One of each [`Role`].
    pub components: Vec<Component>,
    #[serde(default)]
    pub provenance: Value,
}

/// How Nautaz runs the entrypoint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Execution {
    /// It is a Nautaz with the engine inside: the base becomes it.
    #[default]
    Embedded,
    /// It only drives the engine: one process per space, spoken to over a private stream.
    Executor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Runtime,
    Adapter,
}

impl Role {
    pub const ALL: [Self; 2] = [Self::Runtime, Self::Adapter];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::Adapter => "adapter",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    pub role: Role,
    /// Identity: [`content_sha256`] of `files`.
    pub content_sha256: String,
    pub archive: Archive,
    pub files: Vec<FileEntry>,
    /// Paths (in `files`) of the licences and notices.
    pub licenses: Vec<String>,
    /// Where the licence is published. Only for a runtime that is somebody else's file,
    /// unmodified, and does not carry its licence as a file of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_url: Option<String>,
}

impl Component {
    /// Folder name of the installed component: the same content is stored once.
    pub fn id(&self) -> String {
        format!("{}-{}", self.role.as_str(), &self.content_sha256[..32])
    }

    pub fn expanded_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// `foreign`: the unmodified files of an engine that Nautaz does not build.
    fn validate(&self, foreign: bool) -> Result<()> {
        let archive = &self.archive;
        // Joined to the descriptor's folder.
        if !is_name(&archive.file) {
            return Err(invalid(format!("archive file {:?}", archive.file)));
        }
        if archive.size == 0 || archive.size > MAX_ARCHIVE_BYTES {
            return Err(invalid(format!("archive.size {}", archive.size)));
        }
        check_sha256("archive", &archive.sha256)?;
        let mut paths = BTreeSet::new();
        for file in &self.files {
            if !is_safe_path(&file.path) {
                return Err(invalid(format!("file path {:?}", file.path)));
            }
            check_sha256(&file.path, &file.sha256)?;
            if !paths.insert(file.path.as_str()) {
                return Err(invalid(format!("{:?} is listed twice", file.path)));
            }
        }
        for path in &paths {
            if let Some(file) = ancestors(path).find(|dir| paths.contains(dir)) {
                return Err(invalid(format!("{file:?} is both a file and a folder")));
            }
        }
        let published = foreign && self.license_url.as_deref().is_some_and(is_https_url);
        if (self.licenses.is_empty() && !published)
            || !self.licenses.iter().all(|l| paths.contains(l.as_str()))
        {
            return Err(invalid("licenses must name files of the component"));
        }
        if self.content_sha256 != content_sha256(&self.files) {
            return Err(invalid(format!(
                "contentSha256 of the {} is not that of its files",
                self.role.as_str()
            )));
        }
        Ok(())
    }
}

/// Whether a folder name is a [`Component::id`].
pub fn is_component_id(name: &str) -> bool {
    Role::ALL.iter().any(|role| {
        name.strip_prefix(role.as_str())
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|hash| hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
    })
}

/// Identity of a set of files: sha256 of one `path NUL size NUL sha256 NUL x|- LF` line per
/// file, sorted by path. Does not depend on how they are archived.
pub fn content_sha256(files: &[FileEntry]) -> String {
    let mut files: Vec<&FileEntry> = files.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut hasher = Sha256::new();
    for file in files {
        let kind = if file.executable { "x" } else { "-" };
        hasher.update(format!(
            "{}\0{}\0{}\0{kind}\n",
            file.path, file.size, file.sha256
        ));
    }
    nautaz_update::artifact::hex(&hasher.finalize())
}

/// Declared and signed, never guessed from the content or the name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveFormat {
    #[default]
    #[serde(rename = "tar.gz")]
    TarGz,
    /// As Mozilla publishes Firefox.
    #[serde(rename = "tar.xz")]
    TarXz,
}

impl ArchiveFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TarGz => "tar.gz",
            Self::TarXz => "tar.xz",
        }
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Archive {
    pub file: String,
    #[serde(default, skip_serializing_if = "ArchiveFormat::is_default")]
    pub format: ArchiveFormat,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verified {
    pub descriptor: Descriptor,
    /// The exact signed bytes.
    pub payload: Vec<u8>,
    pub key_id: String,
}

impl Descriptor {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let descriptor: Self =
            serde_json::from_slice(bytes).map_err(|e| invalid(format!("descriptor JSON: {e}")))?;
        descriptor.validate()?;
        Ok(descriptor)
    }

    fn validate(&self) -> Result<()> {
        if self.schema != SCHEMA {
            return Err(invalid(format!("unknown schema {:?}", self.schema)));
        }
        if self.engine_name().is_none() {
            return Err(EngineError::new(
                "ENGINE_UNKNOWN",
                format!("{:?} is not an engine Nautaz knows", self.engine),
            ));
        }
        for (name, value) in [
            ("version", &self.version),
            ("nautazVersion", &self.nautaz_version),
            ("buildId", &self.build_id),
            (
                "engineBuild",
                self.engine_build.as_ref().unwrap_or(&self.build_id),
            ),
            ("platform", &self.platform),
        ] {
            if !is_name(value) {
                return Err(invalid(format!("{name} {value:?} is not a plain name")));
            }
        }
        if self.modes.is_empty() {
            return Err(invalid("modes is empty"));
        }
        // Chromium's isolation was checked inside Nautaz; no other engine enters its process.
        let chromium = self.engine_name() == Some(EngineName::Chromium);
        if chromium != (self.execution == Execution::Embedded) {
            return Err(invalid(format!(
                "{} cannot be an engine of execution {:?}",
                self.engine, self.execution
            )));
        }
        if self.execution == Execution::Executor && self.modes != [Mode::Headless] {
            return Err(invalid("an executor only has the headless mode"));
        }
        if Role::ALL.map(|role| self.with_role(role).count()) != [1, 1]
            || self.components.len() != 2
        {
            return Err(invalid("components must be one runtime and one adapter"));
        }
        let files = || self.components.iter().flat_map(|part| &part.files);
        if files().count() > MAX_FILES {
            return Err(invalid(format!("{} files", files().count())));
        }
        let total = files().fold(0u64, |sum, file| sum.saturating_add(file.size));
        if total > MAX_EXPANDED_BYTES {
            return Err(invalid(format!("the files add up to {total} bytes")));
        }
        for component in &self.components {
            let foreign = self.execution == Execution::Executor && component.role == Role::Runtime;
            component.validate(foreign)?;
        }
        let entrypoint = |file: &FileEntry| file.path == self.entrypoint && file.executable;
        if !self.component(Role::Adapter).files.iter().any(entrypoint) {
            return Err(invalid("entrypoint is not an executable of the adapter"));
        }
        let library = |file: &FileEntry| ancestors(&file.path).next() == Some(&self.library_dir);
        let whole = self.execution == Execution::Executor && self.library_dir == ".";
        if !whole && !self.component(Role::Runtime).files.iter().any(library) {
            return Err(invalid("libraryDir is not a folder of the runtime"));
        }
        Ok(())
    }

    fn with_role(&self, role: Role) -> impl Iterator<Item = &Component> {
        self.components.iter().filter(move |part| part.role == role)
    }

    /// Both roles exist after [`Descriptor::parse`].
    pub fn component(&self, role: Role) -> &Component {
        self.with_role(role).next().expect("validated")
    }

    pub fn expanded_bytes(&self) -> u64 {
        self.components.iter().map(Component::expanded_bytes).sum()
    }

    /// What the engine says of itself when it starts.
    pub fn identity(&self) -> EngineIdentity {
        EngineIdentity {
            name: self.engine_name().expect("validated"),
            version: self.version.clone(),
            build: self.engine_build.as_ref().unwrap_or(&self.build_id).clone(),
        }
    }

    /// Always `Some` after [`Descriptor::parse`].
    pub fn engine_name(&self) -> Option<EngineName> {
        EngineName::parse(&self.engine)
    }
}

/// Signs descriptor bytes after validating them (used by the packaging script).
pub fn sign(payload: &[u8], key: &SigningKey) -> Result<Envelope> {
    Descriptor::parse(payload)?;
    Ok(envelope::sign(ENVELOPE_SCHEMA, payload, key))
}

/// Checks the signature against the trusted keys, then parses what it covers.
pub fn verify(envelope: &[u8], trusted: &[VerifyingKey]) -> Result<Verified> {
    let opened = envelope::open(envelope, ENVELOPE_SCHEMA, trusted)
        .map_err(|error| EngineError::new("ENGINE_SIGNATURE_INVALID", error.to_string()))?;
    Ok(Verified {
        descriptor: Descriptor::parse(&opened.payload)?,
        payload: opened.payload,
        key_id: opened.key_id,
    })
}

fn invalid(why: impl Into<String>) -> EngineError {
    EngineError::new("ENGINE_PACKAGE_INVALID", why)
}

fn check_sha256(what: &str, sha: &str) -> Result<()> {
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    if sha.len() == 64 && sha.bytes().all(hex) {
        return Ok(());
    }
    Err(invalid(format!(
        "sha256 of {what:?} is not 64 lowercase hex digits"
    )))
}

fn is_https_url(url: &str) -> bool {
    url.len() <= 512
        && url.bytes().all(|b| b.is_ascii_graphic())
        && url
            .strip_prefix("https://")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
}

/// One path component that is safe to use as a folder name.
pub(crate) fn is_name(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && !text.starts_with('.')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

/// Relative, already normalized, `/`-separated and printable.
pub(crate) fn is_safe_path(path: &str) -> bool {
    path.len() <= 512
        && !path.chars().any(|c| c.is_control() || c == '\\')
        && path
            .split('/')
            .all(|part| !matches!(part, "" | "." | "..") && part.len() <= 255)
}

/// The folders above a path: `a/b` and `a` for `a/b/c`.
pub(crate) fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(path.rsplit_once('/'), |(dir, _)| dir.rsplit_once('/'))
        .map(|(dir, _)| dir)
}

#[cfg(test)]
#[path = "descriptor_tests.rs"]
pub(crate) mod tests;
