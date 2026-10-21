//! Platform-neutral protocol, limits, state and bounded frame storage.
pub mod cancel;
pub mod cli;
pub mod crux;
pub mod gherkin_runner;
pub mod mcp;
pub mod profile;
pub mod theme;

mod protocol;
pub use protocol::*;

#[cfg(test)]
mod tests;
