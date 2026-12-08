//! Spec 042-A: `nautaz connect`, guided MCP setup for coding agents.

pub mod adapters;
pub mod command;
pub mod exec;
pub mod files;
pub mod json_edit;
pub mod ledger;
pub mod observed;
pub mod plan;

pub use command::{ConnectOptions, parse, run};

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// A failed connect/doctor step: stable code, what happened and what to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectError {
    pub code: &'static str,
    pub message: String,
    pub action: String,
}

impl ConnectError {
    pub fn new(code: &'static str, message: impl Into<String>, action: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            action: action.into(),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"code": self.code, "message": self.message, "action": self.action})
    }
}
