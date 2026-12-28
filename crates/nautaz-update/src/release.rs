//! Spec 059 (A01): `latest.json`, what the published release is (`nautaz.release/v1`).
//!
//! A signed envelope with its own schema, so the signature of an update or of an engine
//! package is never valid here. Nothing in it expires: a small project cannot sign again
//! every few weeks, and an expired file would switch updates off. What protects from an old
//! file is [`accept`]: a version older than one already seen is refused.
//!
//! Fields this version does not know are ignored: older copies must keep reading it.

use crate::artifact::is_sha256;
use crate::envelope::{self, Envelope};
use crate::manifest::{ArtifactRef, MANIFEST_SCHEMA, Manifest, PRODUCT};
use crate::version::Version;
use crate::{Result, UpdateError};
use ed25519_dalek::{SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const RELEASE_SCHEMA: &str = "nautaz.release/v1";
pub const RELEASE_ENVELOPE_SCHEMA: &str = "nautaz.release.signed/v1";
pub const RELEASE_URL: &str = "https://nautaz.dev/latest.json";
/// Where a person downloads Nautaz by hand.
pub const DOWNLOAD_PAGE: &str = "https://nautaz.dev/";
pub const MAX_RELEASE_BYTES: u64 = 1 << 20;
const MAX_FILE_BYTES: u64 = 2 << 30;
const MAX_INSTALLED_BYTES: u64 = 8 << 30;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub schema: String,
    pub product: String,
    pub version: String,
    /// `YYYY-MM-DD`, only shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default)]
    pub notes: Notes,
    /// Oldest installed version that may update to this one by itself.
    pub min_compatible_version: String,
    pub files: Vec<ReleaseFile>,
    #[serde(default)]
    pub engines: Vec<ReleaseEngine>,
}

/// Pages with what changed, by language.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Notes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub en: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub es: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFile {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Bytes on disk once unpacked, for archives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseFile {
    /// `linux-deb-x86_64`, `linux-appimage-x86_64`, `linux-tar-x86_64`, `linux-base-x86_64`…
    pub id: String,
    #[serde(flatten)]
    pub file: RemoteFile,
}

/// The engine package that goes with this version: its signed descriptor and archives.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseEngine {
    pub engine: String,
    pub platform: String,
    pub version: String,
    pub descriptor: RemoteFile,
    pub components: Vec<EngineComponent>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EngineComponent {
    pub role: String,
    /// The component's folder in the engines store: one already installed is not downloaded.
    pub id: String,
    #[serde(flatten)]
    pub file: RemoteFile,
}

/// A release signed by a trusted key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRelease {
    pub release: Release,
    pub key_id: String,
}

fn invalid(why: impl Into<String>) -> UpdateError {
    UpdateError::new("RELEASE_INVALID", why)
}

fn is_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with(['.', '-'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
}

impl RemoteFile {
    fn validate(&self) -> Result<()> {
        let name = &self.name;
        if !is_file_name(name) {
            return Err(invalid(format!("{name:?} is not a file name")));
        }
        if !is_page(&self.url) || self.url.rsplit('/').next() != Some(name) {
            return Err(invalid(format!(
                "{name}: its URL is not HTTPS or names another file"
            )));
        }
        if self.size == 0 || self.size > MAX_FILE_BYTES {
            return Err(invalid(format!(
                "{name}: size {} is out of range",
                self.size
            )));
        }
        if self
            .installed_size
            .is_some_and(|size| size > MAX_INSTALLED_BYTES)
        {
            return Err(invalid(format!("{name}: installedSize is out of range")));
        }
        if !is_sha256(&self.sha256) {
            return Err(invalid(format!(
                "{name}: sha256 must be 64 lowercase hex characters"
            )));
        }
        Ok(())
    }

    pub fn artifact(&self) -> ArtifactRef {
        ArtifactRef {
            url: self.url.clone(),
            sha256: self.sha256.clone(),
            size: self.size,
        }
    }

    /// Bytes it takes once installed.
    pub fn on_disk(&self) -> u64 {
        self.installed_size.unwrap_or(self.size)
    }
}

/// A URL that can be opened in the user's browser.
fn is_page(url: &str) -> bool {
    url.strip_prefix("https://")
        .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && url.len() <= 500
        && url
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"\"'<>\\`".contains(&b))
}

impl Release {
    pub fn version(&self) -> Result<Version> {
        Version::parse(&self.version).map_err(|error| invalid(error.message))
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema != RELEASE_SCHEMA {
            return Err(invalid(format!("unknown schema {:?}", self.schema)));
        }
        if self.product != PRODUCT {
            return Err(invalid(format!("product must be {PRODUCT:?}")));
        }
        let min =
            Version::parse(&self.min_compatible_version).map_err(|error| invalid(error.message))?;
        if min > self.version()? {
            return Err(invalid("minCompatibleVersion is newer than version"));
        }
        for page in [&self.notes.en, &self.notes.es].into_iter().flatten() {
            if !is_page(page) {
                return Err(invalid("the notes are not HTTPS pages"));
            }
        }
        if self.files.is_empty() {
            return Err(invalid("there are no files"));
        }
        for (index, file) in self.files.iter().enumerate() {
            file.file.validate()?;
            if self.files[..index].iter().any(|other| other.id == file.id) {
                return Err(invalid(format!("{} is repeated", file.id)));
            }
        }
        for engine in &self.engines {
            engine.descriptor.validate()?;
            for component in &engine.components {
                component.file.validate()?;
                if !is_file_name(&component.id) {
                    return Err(invalid(format!("{:?} is not a component", component.id)));
                }
            }
        }
        Ok(())
    }

    pub fn file(&self, id: &str) -> Option<&RemoteFile> {
        self.files
            .iter()
            .find(|file| file.id == id)
            .map(|file| &file.file)
    }

    pub fn engine(&self, engine: &str, platform: &str) -> Option<&ReleaseEngine> {
        self.engines
            .iter()
            .find(|found| found.engine == engine && found.platform == platform)
    }

    /// What the managed folder keeps as the manifest of the installed version (F46).
    pub fn manifest(&self, file: &RemoteFile, platform: &str) -> Manifest {
        Manifest {
            schema: MANIFEST_SCHEMA.into(),
            product: PRODUCT.into(),
            version: self.version.clone(),
            platform: platform.into(),
            artifact: file.artifact(),
            min_compatible_version: self.min_compatible_version.clone(),
            released_at: self.published_at.clone(),
            notes: self.notes.en.clone(),
        }
    }
}

fn parse(bytes: &[u8]) -> Result<Release> {
    let release: Release =
        serde_json::from_slice(bytes).map_err(|error| invalid(format!("JSON: {error}")))?;
    release.validate()?;
    Ok(release)
}

pub fn sign(bytes: &[u8], key: &SigningKey) -> Result<Envelope> {
    parse(bytes)?;
    Ok(envelope::sign(RELEASE_ENVELOPE_SCHEMA, bytes, key))
}

/// Only bytes covered by the signature of a trusted key are read as a release.
pub fn verify(envelope: &[u8], trusted: &[VerifyingKey]) -> Result<VerifiedRelease> {
    if envelope.len() as u64 > MAX_RELEASE_BYTES {
        return Err(invalid("the file is too big to be a release"));
    }
    let opened = envelope::open(envelope, RELEASE_ENVELOPE_SCHEMA, trusted)?;
    Ok(VerifiedRelease {
        release: parse(&opened.payload)?,
        key_id: opened.key_id,
    })
}

/// A server that hands out an old signed file would hide a release: a version older than one
/// already seen is not believed.
pub fn accept(release: &Release, seen: Option<&Version>) -> Result<()> {
    let version = release.version()?;
    match seen {
        Some(seen) if version < *seen => Err(UpdateError::new(
            "RELEASE_OLDER_THAN_SEEN",
            format!(
                "the server says the latest version is {version}, but {seen} was already published"
            ),
        )),
        _ => Ok(()),
    }
}

/// What the published release is for the installed version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    UpToDate,
    Available,
    /// The user asked not to be told about this one; asking by hand still offers it.
    Skipped,
    /// Newer, but this version is too old to update to it by itself.
    TooOld,
}

pub fn offer(release: &Release, installed: &Version, skipped: Option<&str>) -> Result<Offer> {
    let version = release.version()?;
    if version <= *installed {
        return Ok(Offer::UpToDate);
    }
    let min = Version::parse(&release.min_compatible_version)?;
    Ok(if skipped == Some(release.version.as_str()) {
        Offer::Skipped
    } else if *installed < min {
        Offer::TooOld
    } else {
        Offer::Available
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::keys;

    pub(crate) fn remote(name: &str) -> RemoteFile {
        RemoteFile {
            name: name.into(),
            url: format!("https://github.com/x/releases/download/v1/{name}"),
            size: 10,
            sha256: "a".repeat(64),
            installed_size: None,
        }
    }

    pub(crate) fn sample(version: &str) -> Release {
        Release {
            schema: RELEASE_SCHEMA.into(),
            product: PRODUCT.into(),
            version: version.into(),
            published_at: Some("2026-12-27".into()),
            notes: Notes::default(),
            min_compatible_version: "0.11.0".into(),
            files: vec![ReleaseFile {
                id: "linux-deb-x86_64".into(),
                file: remote("n.deb"),
            }],
            engines: Vec::new(),
        }
    }

    fn signed(release: &Release, key: &SigningKey) -> Vec<u8> {
        let bytes = serde_json::to_vec(release).unwrap();
        serde_json::to_vec(&sign(&bytes, key).unwrap()).unwrap()
    }

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn a01_only_a_trusted_key_makes_a_release() {
        let (ours, other) = (keys::generate().unwrap(), keys::generate().unwrap());
        let trusted = [ours.verifying_key()];
        let good = signed(&sample("0.12.0"), &ours);
        let verified = verify(&good, &trusted).unwrap();
        assert_eq!(verified.release.version, "0.12.0");
        assert_eq!(verified.key_id, keys::key_id(&trusted[0]));
        let error = verify(&signed(&sample("0.12.0"), &other), &trusted).unwrap_err();
        assert_eq!(error.code, "UNKNOWN_KEY");
        assert_eq!(verify(&good, &[]).unwrap_err().code, "UNKNOWN_KEY");
    }

    #[test]
    fn a01_altered_bytes_and_other_signatures_are_refused() {
        let key = keys::generate().unwrap();
        let trusted = [key.verifying_key()];
        let mut value: serde_json::Value =
            serde_json::from_slice(&signed(&sample("0.12.0"), &key)).unwrap();
        let other: serde_json::Value =
            serde_json::from_slice(&signed(&sample("0.13.0"), &key)).unwrap();
        value["payload"] = other["payload"].clone();
        let error = verify(&serde_json::to_vec(&value).unwrap(), &trusted).unwrap_err();
        assert_eq!(error.code, "BAD_SIGNATURE");
        // Same key, another kind of message.
        let bytes = serde_json::to_vec(&sample("0.12.0")).unwrap();
        let update = envelope::sign("nautaz.update.signed/v1", &bytes, &key);
        assert!(verify(&serde_json::to_vec(&update).unwrap(), &trusted).is_err());
        let huge = vec![b' '; MAX_RELEASE_BYTES as usize + 1];
        assert_eq!(verify(&huge, &trusted).unwrap_err().code, "RELEASE_INVALID");
    }

    #[test]
    fn a01_a_version_older_than_one_seen_is_refused() {
        let release = sample("0.12.0");
        accept(&release, None).unwrap();
        accept(&release, Some(&v("0.12.0"))).unwrap();
        accept(&release, Some(&v("0.11.0"))).unwrap();
        let error = accept(&release, Some(&v("0.12.1"))).unwrap_err();
        assert_eq!(error.code, "RELEASE_OLDER_THAN_SEEN");
    }

    /// Spec 047: 0.11.0 reads the list, takes "chromium" and looks at no origin until it
    /// downloads a file of its own. Its rules are the ones of this module.
    #[test]
    fn a01_a_release_with_two_engines_reads_as_one_with_chromium() {
        let key = keys::generate().unwrap();
        let mut release = sample("0.12.0");
        let engine = |name: &str, version: &str, runtime: RemoteFile| ReleaseEngine {
            engine: name.into(),
            platform: "linux-x86_64".into(),
            version: version.into(),
            descriptor: remote(&format!("{name}.signed.json")),
            components: vec![
                EngineComponent {
                    role: "runtime".into(),
                    id: format!("runtime-{}", "a".repeat(64)),
                    file: runtime,
                },
                EngineComponent {
                    role: "adapter".into(),
                    id: format!("adapter-{}", "b".repeat(64)),
                    file: remote(&format!("{name}-adapter.tar.gz")),
                },
            ],
        };
        let mozilla = RemoteFile {
            url: "https://archive.mozilla.org/pub/firefox/releases/162.0.2/linux-x86_64/en-US/firefox-162.0.2.tar.xz".into(),
            ..remote("firefox-162.0.2.tar.xz")
        };
        release.engines = vec![
            engine("chromium", "154", remote("chromium.tar.gz")),
            engine("firefox", "162.0.2", mozilla),
        ];
        let trusted = [key.verifying_key()];
        let read = verify(&signed(&release, &key), &trusted).unwrap().release;
        let chromium = read.engine("chromium", "linux-x86_64").unwrap();
        assert_eq!(chromium.version, "154");
        let firefox = read.engine("firefox", "linux-x86_64").unwrap();
        assert!(firefox.components[0].file.url.contains("mozilla.org"));
    }

    #[test]
    fn a01_unknown_fields_are_for_later_versions() {
        let mut value = serde_json::to_value(sample("0.12.0")).unwrap();
        value["later"] = serde_json::json!({"x": 1});
        value["files"][0]["later"] = serde_json::json!(1);
        parse(&serde_json::to_vec(&value).unwrap()).unwrap();
    }

    #[test]
    fn a09_files_need_https_a_plain_name_a_size_and_a_hash() {
        type Change = fn(&mut RemoteFile);
        let changes: [Change; 8] = [
            |f| f.url = "http://github.com/n.deb".into(),
            |f| f.url = "https://github.com/other.deb".into(),
            |f| f.url = "https://github.com/a b/n.deb".into(),
            |f| f.name = "../n.deb".into(),
            |f| f.name = "-n.deb".into(),
            |f| f.size = 0,
            |f| f.size = MAX_FILE_BYTES + 1,
            |f| f.sha256 = "A".repeat(64),
        ];
        for change in changes {
            let mut release = sample("0.12.0");
            change(&mut release.files[0].file);
            assert_eq!(release.validate().unwrap_err().code, "RELEASE_INVALID");
        }
        let mut release = sample("0.12.0");
        release.files.push(release.files[0].clone());
        assert!(release.validate().is_err(), "repeated id");
        let mut release = sample("0.12.0");
        release.notes.en = Some("javascript:alert(1)".into());
        assert!(release.validate().is_err(), "notes");
    }

    #[test]
    fn a02_what_is_offered_to_each_installed_version() {
        let release = sample("0.12.0");
        let at = |installed: &str, skipped| offer(&release, &v(installed), skipped).unwrap();
        assert_eq!(at("0.12.0", None), Offer::UpToDate);
        assert_eq!(at("0.13.0", None), Offer::UpToDate);
        assert_eq!(at("0.11.0", None), Offer::Available);
        assert_eq!(at("0.11.0", Some("0.12.0")), Offer::Skipped);
        assert_eq!(
            at("0.11.0", Some("0.11.5")),
            Offer::Available,
            "a newer one"
        );
        assert_eq!(at("0.10.0", None), Offer::TooOld);
    }
}
