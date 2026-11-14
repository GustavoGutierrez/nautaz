//! Pure F46 decisions: may this verified manifest be installed, and what happens after the
//! health check or on a manual rollback.
//!
//! Rules:
//! - The manifest platform must equal the running platform (`UPDATE_WRONG_PLATFORM`).
//! - No installed version: install.
//! - Same version as installed: nothing to do (`UpToDate`).
//! - Older than installed: refused (`UPDATE_DOWNGRADE`). A signed older manifest is never a
//!   way back; going back only uses the locally retained `previous` install, so a replayed
//!   old (possibly vulnerable) release cannot be pushed as an "update".
//! - Installed older than `minCompatibleVersion`: refused (`UPDATE_INCOMPATIBLE`); an
//!   intermediate release has to be installed first.
//! - After the swap, anything but a passing health check rolls back.
//! - Manual rollback needs a `previous` install that is older than `current` and not older
//!   than the current manifest's `minCompatibleVersion` (`ROLLBACK_INCOMPATIBLE`).

use crate::manifest::Manifest;
use crate::version::Version;
use crate::{Result, UpdateError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateDecision {
    Install,
    UpToDate,
}

pub fn check_update(
    manifest: &Manifest,
    installed: Option<&Version>,
    platform: &str,
) -> Result<UpdateDecision> {
    if manifest.platform != platform {
        return Err(UpdateError::new(
            "UPDATE_WRONG_PLATFORM",
            format!("manifest is for {}, this is {platform}", manifest.platform),
        ));
    }
    let Some(installed) = installed else {
        return Ok(UpdateDecision::Install);
    };
    let version = manifest.version()?;
    if &version == installed {
        return Ok(UpdateDecision::UpToDate);
    }
    if &version < installed {
        return Err(UpdateError::new(
            "UPDATE_DOWNGRADE",
            format!(
                "{version} is older than the installed {installed}; use `nautaz update rollback`"
            ),
        ));
    }
    let min = manifest.min_compatible()?;
    if installed < &min {
        return Err(UpdateError::new(
            "UPDATE_INCOMPATIBLE",
            format!("{version} requires at least {min} installed, found {installed}"),
        ));
    }
    Ok(UpdateDecision::Install)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthOutcome {
    Passed,
    Failed { exit_code: Option<i32> },
    TimedOut { seconds: u64 },
    NotRun { reason: String },
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterHealth {
    Commit,
    Rollback { reason: String },
}

pub fn after_health(outcome: &HealthOutcome) -> AfterHealth {
    match outcome {
        HealthOutcome::Passed | HealthOutcome::Skipped => AfterHealth::Commit,
        HealthOutcome::Failed { exit_code } => AfterHealth::Rollback {
            reason: match exit_code {
                Some(code) => format!("health check exited with {code}"),
                None => "health check was killed by a signal".into(),
            },
        },
        HealthOutcome::TimedOut { seconds } => AfterHealth::Rollback {
            reason: format!("health check timed out after {seconds} s"),
        },
        HealthOutcome::NotRun { reason } => AfterHealth::Rollback {
            reason: format!("health check could not run: {reason}"),
        },
    }
}

/// `current_manifest` is the verified manifest stored with the current install, if any.
pub fn check_rollback(
    current: &Version,
    current_manifest: Option<&Manifest>,
    previous: Option<&Version>,
) -> Result<()> {
    let Some(previous) = previous else {
        return Err(UpdateError::new(
            "ROLLBACK_UNAVAILABLE",
            "there is no previous install",
        ));
    };
    if previous >= current {
        return Err(UpdateError::new(
            "ROLLBACK_NOT_OLDER",
            format!("previous {previous} is not older than current {current}"),
        ));
    }
    if let Some(manifest) = current_manifest {
        let min = manifest.min_compatible()?;
        if previous < &min {
            return Err(UpdateError::new(
                "ROLLBACK_INCOMPATIBLE",
                format!("{current} is compatible back to {min} only; previous is {previous}"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::sample;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn f46_fresh_install_and_upgrade_are_allowed() {
        let manifest = sample("0.2.0", "0.1.0");
        assert_eq!(
            check_update(&manifest, None, "linux-x86_64").unwrap(),
            UpdateDecision::Install
        );
        assert_eq!(
            check_update(&manifest, Some(&v("0.1.0")), "linux-x86_64").unwrap(),
            UpdateDecision::Install
        );
        assert_eq!(
            check_update(&manifest, Some(&v("0.2.0-rc.1")), "linux-x86_64").unwrap(),
            UpdateDecision::Install
        );
    }

    #[test]
    fn f46_same_version_is_up_to_date() {
        let manifest = sample("0.2.0", "0.1.0");
        assert_eq!(
            check_update(&manifest, Some(&v("0.2.0")), "linux-x86_64").unwrap(),
            UpdateDecision::UpToDate
        );
    }

    #[test]
    fn f46_downgrade_is_refused_even_when_signed() {
        let manifest = sample("0.1.0", "0.1.0");
        let error = check_update(&manifest, Some(&v("0.2.0")), "linux-x86_64").unwrap_err();
        assert_eq!(error.code, "UPDATE_DOWNGRADE");
        let error = check_update(
            &sample("0.2.0-rc.1", "0.1.0"),
            Some(&v("0.2.0")),
            "linux-x86_64",
        )
        .unwrap_err();
        assert_eq!(error.code, "UPDATE_DOWNGRADE");
    }

    #[test]
    fn f46_installed_below_min_compatible_is_refused() {
        let manifest = sample("0.3.0", "0.2.0");
        let error = check_update(&manifest, Some(&v("0.1.9")), "linux-x86_64").unwrap_err();
        assert_eq!(error.code, "UPDATE_INCOMPATIBLE");
        assert_eq!(
            check_update(&manifest, Some(&v("0.2.0")), "linux-x86_64").unwrap(),
            UpdateDecision::Install
        );
    }

    #[test]
    fn f46_platform_must_match() {
        let manifest = sample("0.2.0", "0.1.0");
        let error = check_update(&manifest, None, "macos-aarch64").unwrap_err();
        assert_eq!(error.code, "UPDATE_WRONG_PLATFORM");
    }

    #[test]
    fn f46_only_a_passing_health_check_commits() {
        assert_eq!(after_health(&HealthOutcome::Passed), AfterHealth::Commit);
        assert_eq!(after_health(&HealthOutcome::Skipped), AfterHealth::Commit);
        for outcome in [
            HealthOutcome::Failed { exit_code: Some(1) },
            HealthOutcome::Failed { exit_code: None },
            HealthOutcome::TimedOut { seconds: 120 },
            HealthOutcome::NotRun {
                reason: "missing".into(),
            },
        ] {
            assert!(
                matches!(after_health(&outcome), AfterHealth::Rollback { .. }),
                "{outcome:?}"
            );
        }
    }

    #[test]
    fn f46_manual_rollback_rules() {
        let current = sample("0.3.0", "0.2.0");
        let error = check_rollback(&v("0.3.0"), Some(&current), None).unwrap_err();
        assert_eq!(error.code, "ROLLBACK_UNAVAILABLE");
        check_rollback(&v("0.3.0"), Some(&current), Some(&v("0.2.0"))).unwrap();
        let error = check_rollback(&v("0.3.0"), Some(&current), Some(&v("0.1.0"))).unwrap_err();
        assert_eq!(error.code, "ROLLBACK_INCOMPATIBLE");
        let error = check_rollback(&v("0.3.0"), Some(&current), Some(&v("0.3.0"))).unwrap_err();
        assert_eq!(error.code, "ROLLBACK_NOT_OLDER");
        let error = check_rollback(&v("0.3.0"), Some(&current), Some(&v("0.4.0"))).unwrap_err();
        assert_eq!(error.code, "ROLLBACK_NOT_OLDER");
        // Without a stored manifest (first install by hand) only the ordering is known.
        check_rollback(&v("0.3.0"), None, Some(&v("0.1.0"))).unwrap();
    }
}
