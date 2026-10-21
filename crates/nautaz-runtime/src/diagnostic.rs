//! Backend used when the binary is built without a browser engine.

use nautaz_protocol::{Command, CommandError};
use serde_json::{Value, json};

/// Diagnostic backend does NOT pretend to render a browser.
pub fn diagnostic(command: Command) -> Result<Value, CommandError> {
    command.validate()?;
    match command {
        Command::Capabilities => Ok(
            json!({"product":"Nautaz Browser","cli":"nautaz","engine":"none","build":"protocol-only","browserAvailable":false,"requiredFeature":"cef-engine"}),
        ),
        #[cfg(feature = "crux")]
        Command::Crux {
            url,
            origin,
            form_factor,
            metrics,
            allow_internal,
        } => crate::crux::execute(url, origin, &form_factor, metrics, allow_internal),
        #[cfg(not(feature = "crux"))]
        Command::Crux { .. } => Err(CommandError::new(
            "UNSUPPORTED_ACTION",
            "crux support is not compiled in",
        )),
        _ => Err("ENGINE_UNAVAILABLE: build with --features cef-engine (or desktop)".into()),
    }
}
