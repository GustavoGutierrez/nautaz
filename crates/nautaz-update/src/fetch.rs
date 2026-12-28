//! Spec 059: the port to the network. This crate never opens a connection; `nautaz-download`
//! does, and the tests bring their own.

use crate::Result;
use crate::release::RemoteFile;
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub trait Fetch: Send + Sync {
    /// The bytes of `latest.json`, not verified yet.
    fn release(&self) -> Result<Vec<u8>>;

    /// Writes exactly `file.size` bytes to `to`, a new file; the caller checks the hash.
    /// Stops with `CANCELLED` soon after `cancel` is set.
    fn file(
        &self,
        file: &RemoteFile,
        to: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &AtomicBool,
    ) -> Result<()>;
}
