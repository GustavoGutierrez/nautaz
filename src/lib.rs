//! Platform-neutral protocol, limits, state and bounded frame storage.
pub use nautaz_protocol::*;
pub use nautaz_runtime::*;
pub use nautaz_theme as theme;

pub use nautaz_interfaces::{artifacts, cli, connect, doctor, gherkin_runner, mcp};

pub mod entry;

// Spec 028: `RunWinMain`/`RunConsoleMain` exports of the Windows `nautaz.dll`.
#[cfg(all(windows, feature = "cef-engine"))]
mod win_entry;

#[cfg(test)]
mod tests;
