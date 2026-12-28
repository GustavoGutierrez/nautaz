//! Inbound interfaces for Nautaz: CLI, MCP, Gherkin and the socket client.

pub mod artifacts;
pub mod cli;
pub mod client;
pub mod connect;
pub mod credentials;
pub mod doctor;
#[cfg(unix)]
pub mod engine_health;

#[cfg(feature = "mcp")]
pub mod mcp;

#[cfg(feature = "gherkin")]
pub mod gherkin;
#[cfg(feature = "gherkin")]
pub mod gherkin_ci;
#[cfg(feature = "gherkin")]
pub mod gherkin_project;
#[cfg(feature = "gherkin")]
pub mod gherkin_promote;
#[cfg(feature = "gherkin")]
pub mod gherkin_runner;
/// Spec 057: `nautaz projects` and `nautaz reports`; files only, no daemon or engine.
#[cfg(feature = "gherkin")]
pub mod project_child;
#[cfg(feature = "gherkin")]
pub mod projects;
#[cfg(feature = "gherkin")]
pub mod reports;
