//! The single port between the application runtime and the browser engine.
//!
//! All calls happen on the engine thread (the CEF browser-process UI thread).
//! The trait is synchronous on purpose: CEF owns its message loop, so an async
//! facade would misrepresent the execution model.

use nautaz_protocol::{Command, CommandError};
use serde_json::Value;

pub trait BrowserEngine {
    /// Pumps the engine message loop and processes pending callbacks.
    fn tick(&mut self);

    /// Executes an already validated command.
    fn execute(&mut self, command: Command) -> Result<Value, CommandError>;

    /// Starts an orderly close of every open space.
    fn close_all(&mut self);

    /// `true` once the engine finished closing.
    fn closing_done(&self) -> bool;
}

/// Scriptable engine used by daemon and transport tests.
#[cfg(test)]
pub struct FakeEngine {
    pub closing: bool,
    pub close_all_called: bool,
    pub handler: Handler,
}

#[cfg(test)]
type Handler = Box<dyn FnMut(&Command) -> Result<Value, CommandError> + Send>;

#[cfg(test)]
impl FakeEngine {
    pub fn new(
        handler: impl FnMut(&Command) -> Result<Value, CommandError> + Send + 'static,
    ) -> Self {
        Self {
            closing: false,
            close_all_called: false,
            handler: Box::new(handler),
        }
    }
}

#[cfg(test)]
impl BrowserEngine for FakeEngine {
    fn tick(&mut self) {}

    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        let result = (self.handler)(&command);
        if matches!(&command, Command::Shutdown) {
            self.closing = true;
        }
        result
    }

    fn close_all(&mut self) {
        self.close_all_called = true;
        self.closing = true;
    }

    fn closing_done(&self) -> bool {
        self.closing
    }
}
