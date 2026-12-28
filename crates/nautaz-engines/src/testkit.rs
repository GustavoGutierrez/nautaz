//! Throwaway keys, folders and engine packages for the tests of this crate.

use crate::Host;
use crate::descriptor::{
    Archive, Component, Descriptor, ENVELOPE_SCHEMA, FileEntry, Role, SCHEMA, content_sha256, sign,
};
use crate::{CONTRACT_VERSION, Mode};
use nautaz_update::artifact::{hex, sha256_file};
use nautaz_update::keys::generate;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nautaz-engines-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        // Installed folders are read-only.
        let _ = crate::install::remove_tree(&self.0);
    }
}

pub fn host() -> Host {
    Host {
        nautaz_version: "0.10.0".into(),
        chromium_version: "154.0.34+x".into(),
        platform: "linux-x86_64".into(),
    }
}

/// A tar entry as the archive carries it, which may differ from what the descriptor says.
#[derive(Clone)]
pub enum Entry {
    File(String, Vec<u8>),
    Dir(&'static str),
    Symlink(&'static str, &'static str),
    Hardlink(&'static str, &'static str),
    Fifo(&'static str),
}

pub fn file(name: &str, data: &[u8]) -> Entry {
    Entry::File(name.into(), data.into())
}

pub const LIBRARY: &str = "lib/libcef.so";
pub const CREDITS: &str = "share/CREDITS.html";
pub const ENTRYPOINT: &str = "bin/nautaz";
/// Sizes of the default components of a build with a one-letter name.
pub const RUNTIME_BYTES: u64 = 14;
pub const ADAPTER_BYTES: u64 = 12;

/// A signed descriptor with both archives next to it, in a folder of its own.
pub struct Package {
    pub runtime: PathBuf,
    pub adapter: PathBuf,
    pub envelope: PathBuf,
    pub key: ed25519_dalek::SigningKey,
}

fn header(kind: tar::EntryType, size: u64, name: &str) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(kind);
    header.set_size(size);
    header.set_mode(0o6777);
    // `set_path` refuses the hostile names these tests need.
    header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
    header
}

fn write_archive(path: &Path, entries: &[Entry]) {
    let file = std::fs::File::create(path).unwrap();
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        file,
        flate2::Compression::fast(),
    ));
    for entry in entries {
        let (mut header, data): (_, &[u8]) = match entry {
            Entry::File(name, data) => (
                header(tar::EntryType::Regular, data.len() as u64, name),
                data,
            ),
            Entry::Dir(name) => (header(tar::EntryType::Directory, 0, name), b""),
            Entry::Symlink(name, target) => {
                let mut link = header(tar::EntryType::Symlink, 0, name);
                link.set_link_name_literal(target).unwrap();
                (link, b"")
            }
            Entry::Hardlink(name, target) => {
                let mut link = header(tar::EntryType::Link, 0, name);
                link.set_link_name_literal(target).unwrap();
                (link, b"")
            }
            Entry::Fifo(name) => (header(tar::EntryType::Fifo, 0, name), b""),
        };
        header.set_cksum();
        tar.append(&header, data).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap();
}

/// What a test package contains. By default every build has the same runtime and an adapter
/// of its own.
pub struct Make<'a> {
    pub build: &'a str,
    pub library: &'a [u8],
    /// What the runtime archive really has, if not what the descriptor lists.
    pub runtime_entries: Option<Vec<Entry>>,
    /// Changes to the descriptor before signing it.
    pub edit: &'a dyn Fn(&mut Descriptor),
}

impl<'a> Make<'a> {
    pub fn new(build: &'a str) -> Self {
        Self {
            build,
            library: b"library",
            runtime_entries: None,
            edit: &|_| {},
        }
    }

    pub fn write(self, dir: &Path) -> Package {
        let dir = dir.join(format!("package-{}", self.build));
        std::fs::create_dir_all(&dir).unwrap();
        let component = |role: Role, contents: [(&str, &[u8]); 2], entries: Option<Vec<Entry>>| {
            let archive = dir.join(format!("{}.tar.gz", role.as_str()));
            let entries =
                entries.unwrap_or_else(|| contents.map(|(name, data)| file(name, data)).into());
            write_archive(&archive, &entries);
            let (sha256, size) = sha256_file(&archive).unwrap();
            let files: Vec<FileEntry> = contents
                .iter()
                .map(|(path, data)| FileEntry {
                    path: path.to_string(),
                    size: data.len() as u64,
                    sha256: hex(&Sha256::digest(data)),
                    executable: *path == ENTRYPOINT,
                })
                .collect();
            let archive_entry = Archive {
                file: format!("{}.tar.gz", role.as_str()),
                size,
                sha256,
            };
            let part = Component {
                role,
                content_sha256: content_sha256(&files),
                archive: archive_entry,
                files,
                licenses: vec![contents[1].0.into()],
            };
            (archive, part)
        };
        let engine = format!("engine-{}", self.build);
        let (runtime, runtime_part) = component(
            Role::Runtime,
            [(LIBRARY, self.library), (CREDITS, b"credits")],
            self.runtime_entries,
        );
        let (adapter, adapter_part) = component(
            Role::Adapter,
            [(ENTRYPOINT, engine.as_bytes()), ("share/LICENSE", b"text")],
            None,
        );
        let mut descriptor = Descriptor {
            schema: SCHEMA.into(),
            engine: "chromium".into(),
            version: host().chromium_version,
            nautaz_version: host().nautaz_version,
            build_id: self.build.into(),
            platform: host().platform,
            contract_version: CONTRACT_VERSION,
            execution: Default::default(),
            modes: Mode::ALL.to_vec(),
            entrypoint: ENTRYPOINT.into(),
            library_dir: "lib".into(),
            components: vec![runtime_part, adapter_part],
            provenance: serde_json::Value::Null,
        };
        (self.edit)(&mut descriptor);
        let key = generate().unwrap();
        let signed = sign(&serde_json::to_vec(&descriptor).unwrap(), &key).unwrap();
        assert_eq!(signed.schema, ENVELOPE_SCHEMA);
        let envelope = dir.join(format!("{}.signed.json", self.build));
        std::fs::write(&envelope, serde_json::to_vec(&signed).unwrap()).unwrap();
        Package {
            runtime,
            adapter,
            envelope,
            key,
        }
    }
}

pub fn package(dir: &Path, build: &str) -> Package {
    Make::new(build).write(dir)
}
