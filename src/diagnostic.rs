use super::*;

use serde_json::{Value, json};

/// Diagnostic backend does NOT pretend to render a browser.
pub fn diagnostic(command: Command) -> Result<Value, CommandError> {
    command.validate()?;
    match command {
        Command::Capabilities => Ok(
            json!({"product":"Nautaz Browser","cli":"nautaz","engine":"none","build":"protocol-only","browserAvailable":false,"requiredFeature":"cef-engine"}),
        ),
        Command::Crux {
            url,
            origin,
            form_factor,
            metrics,
            allow_internal,
        } => crate::crux::execute(url, origin, &form_factor, metrics, allow_internal),
        _ => Err("ENGINE_UNAVAILABLE: build with --features cef-engine (or desktop)".into()),
    }
}
