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
    /// Spec 027: `--allow-evaluate`, the process half of the `evaluate` double key. Only
    /// the user's command line sets it (never a socket/MCP request).
    pub allow_evaluate: bool,
    /// Spec 033 (R4): `--allow-evaluate-main-world`, the third key of `world:"main"`
    /// (only with `--allow-evaluate`).
    pub allow_evaluate_main_world: bool,
    /// Spec 017: `--cookie-source <browser>[:<profile>]`, the default import source.
    pub cookie_source: Option<String>,
    /// Spec 019: `--recordings-dir`, `--screenshots-dir`, `--pdf-dir`, `--evidence-dir`
    /// (the engine reads them from the process arguments; kept here for validation).
    pub artifact_dirs: Vec<(nautaz_protocol::ArtifactKind, PathBuf)>,
}
