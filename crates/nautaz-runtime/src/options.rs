//! Bootstrap options shared by the CLI and the CEF host.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServeOptions {
    pub socket: PathBuf,
    pub profile: Option<PathBuf>,
    /// F35 authorized directories (`--downloads-dir` / `--uploads-dir`).
    pub downloads_dir: Option<PathBuf>,
    pub uploads_dir: Option<PathBuf>,
    /// F43: `--headless` forces the headless Ozone platform (no X/Wayland).
    pub headless: bool,
}
