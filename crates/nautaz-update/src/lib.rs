//! F46 (spec 004): signed updates for the Nautaz bundle.
//!
//! - [`manifest`]: the update manifest and its ed25519-signed envelope.
//! - [`envelope`]: the signed envelope itself, shared with engine packages (spec 056).
//! - [`keys`]: key files and key ids. No private key is ever embedded in the repository.
//! - [`artifact`]: size and sha256 verification of the downloaded artifact (never fetched here).
//! - [`policy`]: pure decisions: platform, downgrade/compatibility rules and rollback.
//! - [`install`]: side-by-side install under `<root>/versions/<version>`, `current`/`previous`
//!   symlink swap, health check and automatic rollback (Unix only).
//! - [`release`]: `latest.json`, the published release (spec 059); [`trusted`]: the keys it is
//!   believed from; [`settings`]: what the user decided; [`installed`]: which kind of copy this
//!   is; [`fetch`]: the port to the network.
//! - [`cli`]: `nautaz update keygen|manifest|sign|verify|apply|rollback|status`.
//!
//! Nothing in this crate opens a network connection.

pub mod artifact;
pub mod cli;
pub mod envelope;
pub mod fetch;
pub mod install;
pub mod installed;
pub mod keys;
pub mod manifest;
pub mod policy;
pub mod release;
pub mod settings;
#[cfg(unix)]
pub mod single;
pub mod trusted;
pub mod version;

#[cfg(test)]
pub(crate) mod testutil;

use std::fmt;

/// Error with a stable machine-readable code, printed as `{"ok":false,"error":{...}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateError {
    pub code: &'static str,
    pub message: String,
}

impl UpdateError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for UpdateError {}

pub type Result<T> = std::result::Result<T, UpdateError>;

pub(crate) fn io_error(code: &'static str, context: &str, error: std::io::Error) -> UpdateError {
    UpdateError::new(code, format!("{context}: {error}"))
}

/// Platform id used in manifests and bundle names, e.g. `linux-x86_64`, `macos-aarch64`.
pub fn current_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}
