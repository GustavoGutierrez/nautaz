//! Bounded client-side connect retry (CLI, MCP and Gherkin share it).
//!
//! `nautaz serve & nautaz cli ...` races the daemon: the socket does not exist yet
//! (`NotFound`) or exists but nobody accepts yet (`ConnectionRefused`). Only those two
//! startup errors are retried, with a short exponential backoff, until the connect
//! budget runs out. Every other error (permissions, path too long) fails at once.

use std::io::ErrorKind;
use std::time::Duration;

/// Default connect budget for clients.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Seconds (decimals allowed); `0` disables the retry.
pub const ENV_CONNECT_TIMEOUT: &str = "NAUTAZ_CONNECT_TIMEOUT";
/// Upper bound accepted from the flag or the environment.
pub const MAX_CONNECT_TIMEOUT: Duration = Duration::from_secs(600);

const FIRST_DELAY: Duration = Duration::from_millis(25);
const MAX_DELAY: Duration = Duration::from_millis(250);

/// What a client does after a failed dial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectDecision {
    /// Sleep this long, then dial again.
    Retry(Duration),
    /// Report the error now.
    GiveUp,
}

/// Errors a daemon that is still starting produces.
pub fn is_startup_error(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::NotFound | ErrorKind::ConnectionRefused)
}

/// Delay before retry number `attempt` (0-based): 25 ms doubling up to 250 ms.
pub fn backoff(attempt: u32) -> Duration {
    FIRST_DELAY
        .saturating_mul(1u32.checked_shl(attempt.min(16)).unwrap_or(u32::MAX))
        .min(MAX_DELAY)
}

/// Retry only startup errors while `elapsed < budget`; never sleep past the budget.
pub fn decide(
    kind: ErrorKind,
    attempt: u32,
    elapsed: Duration,
    budget: Duration,
) -> ConnectDecision {
    if !is_startup_error(kind) || elapsed >= budget {
        return ConnectDecision::GiveUp;
    }
    ConnectDecision::Retry(backoff(attempt).min(budget - elapsed))
}

/// Parse `--connect-timeout`/`NAUTAZ_CONNECT_TIMEOUT`: non-negative seconds, ≤ 600.
pub fn parse_connect_timeout(value: &str) -> Result<Duration, String> {
    let seconds: f64 = value
        .trim()
        .parse()
        .map_err(|_| format!("connect timeout must be seconds, got {value:?}"))?;
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(format!(
            "connect timeout must be >= 0 seconds, got {value:?}"
        ));
    }
    let duration = Duration::from_secs_f64(seconds);
    if duration > MAX_CONNECT_TIMEOUT {
        return Err(format!(
            "connect timeout must be <= {} seconds, got {value:?}",
            MAX_CONNECT_TIMEOUT.as_secs()
        ));
    }
    Ok(duration)
}

/// Flag first, then the environment, then [`DEFAULT_CONNECT_TIMEOUT`].
pub fn resolve_connect_timeout(flag: Option<&str>, env: Option<&str>) -> Result<Duration, String> {
    match flag.or(env.filter(|value| !value.trim().is_empty())) {
        Some(value) => parse_connect_timeout(value),
        None => Ok(DEFAULT_CONNECT_TIMEOUT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn only_startup_errors_are_retried() {
        let budget = Duration::from_secs(10);
        assert!(matches!(
            decide(ErrorKind::NotFound, 0, Duration::ZERO, budget),
            ConnectDecision::Retry(_)
        ));
        assert!(matches!(
            decide(ErrorKind::ConnectionRefused, 3, MS(500), budget),
            ConnectDecision::Retry(_)
        ));
        for kind in [
            ErrorKind::PermissionDenied,
            ErrorKind::InvalidInput,
            ErrorKind::TimedOut,
            ErrorKind::Other,
        ] {
            assert_eq!(
                decide(kind, 0, Duration::ZERO, budget),
                ConnectDecision::GiveUp
            );
        }
    }

    #[test]
    fn retry_stops_at_the_budget_and_never_oversleeps() {
        let budget = MS(1000);
        assert_eq!(
            decide(ErrorKind::NotFound, 0, MS(1000), budget),
            ConnectDecision::GiveUp
        );
        assert_eq!(
            decide(ErrorKind::NotFound, 0, MS(1500), budget),
            ConnectDecision::GiveUp
        );
        assert_eq!(
            decide(ErrorKind::NotFound, 9, MS(990), budget),
            ConnectDecision::Retry(MS(10))
        );
    }

    #[test]
    fn zero_budget_disables_the_retry() {
        assert_eq!(
            decide(ErrorKind::NotFound, 0, Duration::ZERO, Duration::ZERO),
            ConnectDecision::GiveUp
        );
    }

    #[test]
    fn backoff_doubles_and_is_capped() {
        assert_eq!(backoff(0), MS(25));
        assert_eq!(backoff(1), MS(50));
        assert_eq!(backoff(3), MS(200));
        assert_eq!(backoff(4), MS(250));
        assert_eq!(backoff(40), MS(250));
        assert_eq!(backoff(u32::MAX), MS(250));
    }

    #[test]
    fn connect_timeout_flag_then_env_then_default() {
        assert_eq!(
            resolve_connect_timeout(None, None),
            Ok(DEFAULT_CONNECT_TIMEOUT)
        );
        assert_eq!(
            resolve_connect_timeout(None, Some("")),
            Ok(DEFAULT_CONNECT_TIMEOUT)
        );
        assert_eq!(resolve_connect_timeout(None, Some("2.5")), Ok(MS(2500)));
        assert_eq!(
            resolve_connect_timeout(Some("0"), Some("5")),
            Ok(Duration::ZERO)
        );
        assert_eq!(
            resolve_connect_timeout(Some("30"), None),
            Ok(Duration::from_secs(30))
        );
        for bad in ["-1", "abc", "NaN", "inf", "601"] {
            assert!(parse_connect_timeout(bad).is_err(), "{bad}");
        }
        assert!(resolve_connect_timeout(None, Some("x")).is_err());
    }
}
