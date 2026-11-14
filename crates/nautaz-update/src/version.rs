//! `MAJOR.MINOR.PATCH[-PRERELEASE]` versions ordered by SemVer 2.0 precedence.
//!
//! Build metadata (`+...`) is rejected: two versions that differ only in build metadata have the
//! same precedence, which would make the downgrade rule ambiguous.

use crate::{Result, UpdateError};
use std::cmp::Ordering;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<String>,
}

impl Version {
    pub fn parse(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        if trimmed.contains('+') {
            return Err(invalid(text, "build metadata is not allowed"));
        }
        let (core, pre) = match trimmed.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (trimmed, None),
        };
        let numbers: Vec<&str> = core.split('.').collect();
        if numbers.len() != 3 {
            return Err(invalid(text, "expected MAJOR.MINOR.PATCH"));
        }
        let mut parsed = [0u64; 3];
        for (slot, part) in parsed.iter_mut().zip(&numbers) {
            *slot = numeric(part)
                .ok_or_else(|| invalid(text, "numbers must be digits without leading zeros"))?;
        }
        let mut ids = Vec::new();
        if let Some(pre) = pre {
            for id in pre.split('.') {
                let all_digits = id.bytes().all(|b| b.is_ascii_digit());
                let valid = !id.is_empty()
                    && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && !(all_digits && id.len() > 1 && id.starts_with('0'));
                if !valid {
                    return Err(invalid(text, "bad prerelease identifier"));
                }
                ids.push(id.to_string());
            }
        }
        Ok(Self {
            major: parsed[0],
            minor: parsed[1],
            patch: parsed[2],
            pre: ids,
        })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // A release has higher precedence than any of its prereleases.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => compare_pre(&self.pre, &other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre.join("."))?;
        }
        Ok(())
    }
}

fn numeric(part: &str) -> Option<u64> {
    // `u64::from_str` accepts a leading `+` and rejects ""; only plain digits pass here.
    let digits = part.bytes().all(|b| b.is_ascii_digit());
    if !digits || (part.len() > 1 && part.starts_with('0')) {
        return None;
    }
    part.parse().ok()
}

fn compare_pre(left: &[String], right: &[String]) -> Ordering {
    for (a, b) in left.iter().zip(right) {
        let order = match (a.parse::<u64>(), b.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            // Numeric identifiers sort before alphanumeric ones.
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => a.cmp(b),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

fn invalid(text: &str, why: &str) -> UpdateError {
    UpdateError::new(
        "VERSION_INVALID",
        format!("invalid version {text:?}: {why}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn f46_version_parses_core_and_prerelease() {
        assert_eq!(
            v("1.2.3"),
            Version {
                major: 1,
                minor: 2,
                patch: 3,
                pre: vec![]
            }
        );
        assert_eq!(v("0.1.0-rc.1").pre, vec!["rc".to_string(), "1".to_string()]);
        assert_eq!(v(" 0.2.0\n").to_string(), "0.2.0");
        assert_eq!(v("1.0.0-alpha.1").to_string(), "1.0.0-alpha.1");
        // A single `0` is a valid numeric identifier; only multi-digit leading zeros are not.
        assert_eq!(v("1.0.0-0.3.7").pre, vec!["0", "3", "7"]);
        assert_eq!(v("0.0.0").to_string(), "0.0.0");
    }

    #[test]
    fn f46_version_rejects_malformed_input() {
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.x",
            "1.2.3+build",
            "1.2.3-",
            "1.2.3-a..b",
            "01.2.3",
            "1.2.3-01",
            "-1.2.3",
            "1.2.3-ü",
        ] {
            let error = Version::parse(bad).unwrap_err();
            assert_eq!(error.code, "VERSION_INVALID", "{bad:?}");
        }
    }

    #[test]
    fn f46_version_precedence_follows_semver() {
        let ordered = [
            "0.1.0",
            "0.1.1",
            "0.2.0-alpha",
            "0.2.0-alpha.1",
            "0.2.0-alpha.beta",
            "0.2.0-beta.2",
            "0.2.0-beta.11",
            "0.2.0-rc.1",
            "0.2.0",
            "0.10.0",
            "1.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
            assert!(v(pair[1]) > v(pair[0]));
        }
        assert_eq!(v("1.2.3").cmp(&v("1.2.3")), Ordering::Equal);
    }
}
