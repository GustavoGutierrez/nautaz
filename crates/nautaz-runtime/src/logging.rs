//! Logging bootstrap for the Nautaz daemon and CLI.
//!
//! Logs go to **stderr**; stdout stays reserved for protocol responses.
//! `NAUTAZ_LOG` selects the filter (for example `warn`, `info`,
//! `nautaz_runtime=debug`); the default is `warn`.

/// Installs the stderr subscriber once. Later calls are no-ops.
pub fn init_logging() {
    use std::io::IsTerminal;

    let filter = std::env::var("NAUTAZ_LOG").unwrap_or_else(|_| "warn".to_string());
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .with_ansi(std::io::stderr().is_terminal())
        .with_writer(std::io::stderr)
        .try_init();
}

#[cfg(test)]
mod tests {
    #[test]
    fn init_logging_is_idempotent() {
        super::init_logging();
        super::init_logging();
    }
}
