//! Platform-neutral protocol, limits, state and bounded frame storage.
pub use nautaz_protocol::*;
pub use nautaz_runtime::*;
pub use nautaz_theme as theme;

pub use nautaz_interfaces::{artifacts, cli, connect, doctor, gherkin_runner, mcp};

mod engines;
pub mod entry;
// Spec 059: a new release, installed when the person approves.
mod updates;

// Spec 042-A: the window assistant's port, implemented with `nautaz-interfaces`.
#[cfg(feature = "window")]
mod agent_connect;

// Specs 055–057: the port of Settings › «Motores web», implemented with `nautaz-engines`.
#[cfg(feature = "window")]
mod engine_manager;
// Spec 057: the window's «Proyectos» and «Informes» pages on `nautaz-interfaces`.
#[cfg(feature = "window")]
mod library;

// Spec 028: `RunWinMain`/`RunConsoleMain` exports of the Windows `nautaz.dll`.
#[cfg(all(windows, feature = "cef-engine"))]
mod win_entry;

#[cfg(test)]
mod tests;
