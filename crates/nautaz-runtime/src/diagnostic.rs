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
        // Layout is presentation of the desktop mosaic: an explicit no-op, never an error.
        Command::Layout {
            action,
            space,
            fit_viewport,
            ..
        } => {
            let action =
                nautaz_protocol::parse_layout_request(&action, space.as_deref(), fit_viewport)?;
            Ok(nautaz_protocol::layout_no_desktop(&action))
        }
        _ => Err("ENGINE_UNAVAILABLE: build with --features cef-engine (or desktop)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_protocol::Request;

    #[test]
    fn layout_without_desktop_is_an_explicit_no_op() {
        let run = |json: &str| {
            let request: Request = serde_json::from_str(json).unwrap();
            diagnostic(request.command)
        };
        let maximize = run(
            r#"{"id":"1","method":"layout","params":{"action":"maximize","space":"s","fitViewport":true}}"#,
        )
        .unwrap();
        assert_eq!(maximize["applied"], false);
        assert_eq!(maximize["reason"], "NO_DESKTOP");
        let status = run(r#"{"id":"1","method":"layout","params":{"action":"status"}}"#).unwrap();
        assert_eq!(status["mode"], "grid");
        assert_eq!(status["desktop"], false);
        assert_eq!(
            run(r#"{"id":"1","method":"layout","params":{"action":"maximize"}}"#)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
    }
}
