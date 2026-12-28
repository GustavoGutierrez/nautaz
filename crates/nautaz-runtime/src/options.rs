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
    /// Spec 057 (N05): `--require-engine [name]`, checked before anything starts.
    pub require_engine: Option<nautaz_protocol::RequiredEngine>,
    /// Spec 056 (M03): `--engine <name>`, the engine of the spaces that do not ask for one.
    pub engine: Option<nautaz_protocol::EngineName>,
}

/// `--downloads-dir <dir>` / `--uploads-dir=<dir>` of this process (stdin and window modes).
pub fn path_arg(flag: &str) -> Result<Option<std::path::PathBuf>, String> {
    let mut args = std::env::args().skip(1);
    let prefix = format!("{flag}=");
    while let Some(arg) = args.next() {
        let value = if arg == flag {
            args.next()
        } else {
            arg.strip_prefix(&prefix).map(str::to_string)
        };
        if arg == flag || arg.starts_with(&prefix) {
            return match value.filter(|v| !v.is_empty()) {
                Some(value) => Ok(Some(value.into())),
                None => Err(format!("INVALID_ARGUMENT: {flag} requires a directory")),
            };
        }
    }
    Ok(None)
}
