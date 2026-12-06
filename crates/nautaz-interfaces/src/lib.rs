//! Inbound interfaces for Nautaz: CLI, MCP, Gherkin and the socket client.

pub mod artifacts;
pub mod cli;
pub mod client;

#[cfg(feature = "mcp")]
pub mod mcp;

#[cfg(feature = "gherkin")]
pub mod gherkin;
#[cfg(feature = "gherkin")]
pub mod gherkin_runner;
