//! Update manifest (`nautaz.update/v1`) and its signed envelope (`nautaz.update.signed/v1`).
//!
//! The envelope carries the manifest as base64 of its exact bytes, so no JSON canonicalization
//! is needed: the signature covers `DOMAIN || payload_bytes`. The domain tag keeps a Nautaz
//! update signature from being valid for any other message signed with the same key.

use crate::keys::key_id;
use crate::version::Version;
use crate::{Result, UpdateError};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const MANIFEST_SCHEMA: &str = "nautaz.update/v1";
pub const ENVELOPE_SCHEMA: &str = "nautaz.update.signed/v1";
pub const PRODUCT: &str = "nautaz";
const DOMAIN: &[u8] = b"nautaz.update.signed/v1\0";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub schema: String,
    pub product: String,
    pub version: String,
    /// `<os>-<arch>` as in [`crate::current_platform`], e.g. `linux-x86_64`.
    pub platform: String,
    pub artifact: ArtifactRef,
    /// Oldest version this release shares profile/state format with: the oldest installed
    /// version that may update to it, and the oldest version it may roll back to.
    pub min_compatible_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactRef {
    /// Where the artifact is published (https URL or relative path). Never fetched by Nautaz.
    pub url: String,
    /// Lowercase hex sha256 of the artifact bytes.
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignedManifest {
    pub schema: String,
    pub key_id: String,
    pub payload: String,
    pub signature: String,
}

impl Manifest {
    pub fn version(&self) -> Result<Version> {
        Version::parse(&self.version)
    }

    pub fn min_compatible(&self) -> Result<Version> {
        Version::parse(&self.min_compatible_version)
    }

    /// Structural checks; every verified manifest has passed them.
    pub fn validate(&self) -> Result<()> {
        if self.schema != MANIFEST_SCHEMA {
            return Err(manifest_invalid(format!(
                "unknown schema {:?}",
                self.schema
            )));
        }
        if self.product != PRODUCT {
            return Err(manifest_invalid(format!("product must be {PRODUCT:?}")));
        }
        let version = self.version().map_err(|e| manifest_invalid(e.message))?;
        let min = self
            .min_compatible()
            .map_err(|e| manifest_invalid(e.message))?;
        if min > version {
            return Err(manifest_invalid(
                "minCompatibleVersion is newer than version",
            ));
        }
        let part = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        let platform_ok = self
            .platform
            .split_once('-')
            .is_some_and(|(os, arch)| part(os) && part(arch));
        if !platform_ok {
            return Err(manifest_invalid(format!(
                "platform {:?} is not <os>-<arch>",
                self.platform
            )));
        }
        let sha = &self.artifact.sha256;
        let lower_hex = sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if sha.len() != 64 || !lower_hex {
            return Err(manifest_invalid(
                "artifact.sha256 must be 64 lowercase hex chars",
            ));
        }
        if self.artifact.size == 0 {
            return Err(manifest_invalid("artifact.size must be positive"));
        }
        let url = self.artifact.url.trim();
        if url.is_empty() || url.chars().any(char::is_whitespace) {
            return Err(manifest_invalid(
                "artifact.url must be a non-empty URL or path",
            ));
        }
        Ok(())
    }
}

fn manifest_invalid(why: impl Into<String>) -> UpdateError {
    UpdateError::new("MANIFEST_INVALID", why)
}

/// Sign the exact manifest bytes after validating them.
pub fn sign(manifest_bytes: &[u8], key: &SigningKey) -> Result<SignedManifest> {
    parse_manifest(manifest_bytes)?;
    let signature = key.sign(&signed_message(manifest_bytes));
    Ok(SignedManifest {
        schema: ENVELOPE_SCHEMA.into(),
        key_id: key_id(&key.verifying_key()),
        payload: STANDARD.encode(manifest_bytes),
        signature: STANDARD.encode(signature.to_bytes()),
    })
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_slice(bytes)
        .map_err(|e| manifest_invalid(format!("manifest JSON: {e}")))?;
    manifest.validate()?;
    Ok(manifest)
}

/// Verify an envelope against trusted keys and return the validated manifest.
pub fn verify(envelope_bytes: &[u8], trusted: &[VerifyingKey]) -> Result<Manifest> {
    let envelope_invalid = |why: String| UpdateError::new("ENVELOPE_INVALID", why);
    let envelope: SignedManifest = serde_json::from_slice(envelope_bytes)
        .map_err(|e| envelope_invalid(format!("envelope JSON: {e}")))?;
    if envelope.schema != ENVELOPE_SCHEMA {
        return Err(envelope_invalid(format!(
            "unknown envelope schema {:?}",
            envelope.schema
        )));
    }
    let key = trusted
        .iter()
        .find(|key| key_id(key) == envelope.key_id)
        .ok_or_else(|| {
            UpdateError::new(
                "UNKNOWN_KEY",
                format!("no trusted key with id {:?}", envelope.key_id),
            )
        })?;
    let payload = STANDARD
        .decode(envelope.payload.as_bytes())
        .map_err(|e| envelope_invalid(format!("payload base64: {e}")))?;
    let bad_signature = || {
        UpdateError::new(
            "BAD_SIGNATURE",
            "signature does not verify with the trusted key",
        )
    };
    let signature_bytes: [u8; 64] = STANDARD
        .decode(envelope.signature.as_bytes())
        .map_err(|_| bad_signature())?
        .try_into()
        .map_err(|_| bad_signature())?;
    let signature = Signature::from_bytes(&signature_bytes);
    key.verify_strict(&signed_message(&payload), &signature)
        .map_err(|_| bad_signature())?;
    // Only bytes covered by a valid signature are parsed as a manifest.
    parse_manifest(&payload)
}

fn signed_message(payload: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(DOMAIN.len() + payload.len());
    message.extend_from_slice(DOMAIN);
    message.extend_from_slice(payload);
    message
}

#[cfg(test)]
pub(crate) fn sample(version: &str, min: &str) -> Manifest {
    Manifest {
        schema: MANIFEST_SCHEMA.into(),
        product: PRODUCT.into(),
        version: version.into(),
        platform: "linux-x86_64".into(),
        artifact: ArtifactRef {
            url: format!("nautaz-{version}-linux-x86_64.tar.gz"),
            sha256: "ab".repeat(32),
            size: 42,
        },
        min_compatible_version: min.into(),
        released_at: None,
        notes: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::generate;

    fn bytes(manifest: &Manifest) -> Vec<u8> {
        serde_json::to_vec(manifest).unwrap()
    }

    fn envelope(signed: &SignedManifest) -> Vec<u8> {
        serde_json::to_vec(signed).unwrap()
    }

    #[test]
    fn f46_valid_signature_returns_the_manifest() {
        let key = generate().unwrap();
        let manifest = sample("0.2.0", "0.1.0");
        let signed = sign(&bytes(&manifest), &key).unwrap();
        assert_eq!(signed.schema, ENVELOPE_SCHEMA);
        assert_eq!(signed.key_id, key_id(&key.verifying_key()));
        let other = generate().unwrap().verifying_key();
        let verified = verify(&envelope(&signed), &[other, key.verifying_key()]).unwrap();
        assert_eq!(verified, manifest);
    }

    #[test]
    fn f46_tampered_payload_or_signature_is_rejected() {
        let key = generate().unwrap();
        let signed = sign(&bytes(&sample("0.2.0", "0.1.0")), &key).unwrap();
        let trusted = [key.verifying_key()];

        // Payload swapped for another valid manifest (e.g. a different sha256).
        let mut evil = sample("0.2.0", "0.1.0");
        evil.artifact.sha256 = "cd".repeat(32);
        let mut tampered = signed.clone();
        tampered.payload = STANDARD.encode(bytes(&evil));
        assert_eq!(
            verify(&envelope(&tampered), &trusted).unwrap_err().code,
            "BAD_SIGNATURE"
        );

        // One flipped bit in the signature.
        let mut sig = STANDARD.decode(&signed.signature).unwrap();
        sig[10] ^= 1;
        let mut tampered = signed.clone();
        tampered.signature = STANDARD.encode(sig);
        assert_eq!(
            verify(&envelope(&tampered), &trusted).unwrap_err().code,
            "BAD_SIGNATURE"
        );

        // Truncated signature and non-base64 payload.
        let mut tampered = signed.clone();
        tampered.signature = STANDARD.encode([0u8; 10]);
        assert_eq!(
            verify(&envelope(&tampered), &trusted).unwrap_err().code,
            "BAD_SIGNATURE"
        );
        let mut tampered = signed.clone();
        tampered.payload = "%%%".into();
        assert_eq!(
            verify(&envelope(&tampered), &trusted).unwrap_err().code,
            "ENVELOPE_INVALID"
        );
    }

    #[test]
    fn f46_unknown_or_lying_key_ids_are_rejected() {
        let key = generate().unwrap();
        let attacker = generate().unwrap();
        let manifest = bytes(&sample("0.2.0", "0.1.0"));

        // Signed by a key nobody trusts.
        let signed = sign(&manifest, &attacker).unwrap();
        let error = verify(&envelope(&signed), &[key.verifying_key()]).unwrap_err();
        assert_eq!(error.code, "UNKNOWN_KEY");

        // Attacker signature relabelled with the trusted key id.
        let mut relabelled = signed.clone();
        relabelled.key_id = key_id(&key.verifying_key());
        let error = verify(&envelope(&relabelled), &[key.verifying_key()]).unwrap_err();
        assert_eq!(error.code, "BAD_SIGNATURE");

        // No trusted keys at all.
        let signed = sign(&manifest, &key).unwrap();
        assert_eq!(
            verify(&envelope(&signed), &[]).unwrap_err().code,
            "UNKNOWN_KEY"
        );
    }

    #[test]
    fn f46_signature_is_domain_separated() {
        let key = generate().unwrap();
        let manifest = bytes(&sample("0.2.0", "0.1.0"));
        // A raw ed25519 signature over the manifest bytes (no domain tag) must not verify.
        let raw = key.sign(&manifest);
        let forged = SignedManifest {
            schema: ENVELOPE_SCHEMA.into(),
            key_id: key_id(&key.verifying_key()),
            payload: STANDARD.encode(&manifest),
            signature: STANDARD.encode(raw.to_bytes()),
        };
        let error = verify(&envelope(&forged), &[key.verifying_key()]).unwrap_err();
        assert_eq!(error.code, "BAD_SIGNATURE");
    }

    #[test]
    fn f46_envelope_and_manifest_shapes_are_strict() {
        let key = generate().unwrap();
        let trusted = [key.verifying_key()];
        assert_eq!(
            verify(b"not json", &trusted).unwrap_err().code,
            "ENVELOPE_INVALID"
        );

        let mut signed = sign(&bytes(&sample("0.2.0", "0.1.0")), &key).unwrap();
        signed.schema = "nautaz.update.signed/v0".into();
        assert_eq!(
            verify(&envelope(&signed), &trusted).unwrap_err().code,
            "ENVELOPE_INVALID"
        );

        let mut value =
            serde_json::to_value(sign(&bytes(&sample("0.2.0", "0.1.0")), &key).unwrap()).unwrap();
        value["extra"] = serde_json::json!(1);
        let error = verify(&serde_json::to_vec(&value).unwrap(), &trusted).unwrap_err();
        assert_eq!(error.code, "ENVELOPE_INVALID");

        // A correctly signed payload that is not a valid manifest is still refused, and
        // `sign` refuses to sign it in the first place.
        let mut extra = serde_json::to_value(sample("0.2.0", "0.1.0")).unwrap();
        extra["unexpected"] = serde_json::json!(true);
        let payload = serde_json::to_vec(&extra).unwrap();
        assert_eq!(sign(&payload, &key).unwrap_err().code, "MANIFEST_INVALID");
        let signature = key.sign(&signed_message(&payload));
        let forged = SignedManifest {
            schema: ENVELOPE_SCHEMA.into(),
            key_id: key_id(&key.verifying_key()),
            payload: STANDARD.encode(&payload),
            signature: STANDARD.encode(signature.to_bytes()),
        };
        assert_eq!(
            verify(&envelope(&forged), &trusted).unwrap_err().code,
            "MANIFEST_INVALID"
        );
    }

    #[test]
    fn f46_manifest_validation_rules() {
        assert!(sample("0.2.0", "0.1.0").validate().is_ok());
        assert!(sample("0.2.0", "0.2.0").validate().is_ok());
        type Mutation = Box<dyn Fn(&mut Manifest)>;
        let cases: Vec<(&str, Mutation)> = vec![
            ("schema", Box::new(|m| m.schema = "nautaz.update/v2".into())),
            ("product", Box::new(|m| m.product = "other".into())),
            ("version", Box::new(|m| m.version = "2".into())),
            ("min", Box::new(|m| m.min_compatible_version = "x".into())),
            (
                "min above version",
                Box::new(|m| m.min_compatible_version = "0.3.0".into()),
            ),
            ("platform", Box::new(|m| m.platform = "Linux x86".into())),
            (
                "platform empty arch",
                Box::new(|m| m.platform = "linux-".into()),
            ),
            ("sha short", Box::new(|m| m.artifact.sha256 = "ab".into())),
            (
                "sha upper",
                Box::new(|m| m.artifact.sha256 = "AB".repeat(32)),
            ),
            ("size", Box::new(|m| m.artifact.size = 0)),
            ("url", Box::new(|m| m.artifact.url = " ".into())),
        ];
        for (name, mutate) in cases {
            let mut manifest = sample("0.2.0", "0.1.0");
            mutate(&mut manifest);
            let error = manifest.validate().unwrap_err();
            assert_eq!(error.code, "MANIFEST_INVALID", "{name}");
        }
    }
}
