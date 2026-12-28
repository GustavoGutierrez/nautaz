//! Spec 059: the release keys this Nautaz trusts, compiled in. The same key signs
//! `latest.json` and the engine packages, each with its own schema.
//!
//! To rotate: publish a version with both keys here, and sign with the new one once that
//! version is the oldest compatible one.

use crate::keys;
pub use ed25519_dalek::{SigningKey, VerifyingKey};

/// `(key id, public key)`.
const RELEASE_KEYS: &[(&str, &str)] = &[(
    "e4a40da3b243f467",
    "LaZLsFWfHBGPZSUmWQ0NsIn5idUEFUnQXMsBbj0Xxpg=",
)];

/// Debug builds only: the disposable key of a test, in place of the real ones.
#[cfg(debug_assertions)]
pub const ENV_TEST_KEY: &str = "NAUTAZ_TEST_RELEASE_KEY";

pub fn release_keys() -> Vec<VerifyingKey> {
    #[cfg(debug_assertions)]
    if let Ok(key) = std::env::var(ENV_TEST_KEY) {
        return keys::load_public(&key).into_iter().collect();
    }
    RELEASE_KEYS
        .iter()
        .map(|(_, key)| keys::parse_public(key).expect("a compiled key is valid"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a01_the_compiled_keys_are_the_ones_named() {
        for (id, key) in RELEASE_KEYS {
            assert_eq!(keys::key_id(&keys::parse_public(key).unwrap()), *id);
        }
    }
}
