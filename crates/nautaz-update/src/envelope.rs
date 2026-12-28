//! ed25519-signed envelope: the exact payload bytes in base64 plus a signature.
//!
//! The signature covers `schema || 0x00 || payload`, so an envelope signed for one purpose
//! never verifies as another, and no JSON canonicalization is needed.

use crate::keys::key_id;
use crate::{Result, UpdateError};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Envelope {
    pub schema: String,
    pub key_id: String,
    pub payload: String,
    pub signature: String,
}

/// A payload whose signature verified, and the key that signed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub payload: Vec<u8>,
    pub key_id: String,
}

pub fn sign(schema: &str, payload: &[u8], key: &SigningKey) -> Envelope {
    Envelope {
        schema: schema.into(),
        key_id: key_id(&key.verifying_key()),
        payload: STANDARD.encode(payload),
        signature: STANDARD.encode(key.sign(&signed_message(schema, payload)).to_bytes()),
    }
}

/// The payload of an envelope of this `schema` signed by one of the `trusted` keys.
pub fn open(envelope_bytes: &[u8], schema: &str, trusted: &[VerifyingKey]) -> Result<Opened> {
    let envelope_invalid = |why: String| UpdateError::new("ENVELOPE_INVALID", why);
    let envelope: Envelope = serde_json::from_slice(envelope_bytes)
        .map_err(|e| envelope_invalid(format!("envelope JSON: {e}")))?;
    if envelope.schema != schema {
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
    let signature: [u8; 64] = STANDARD
        .decode(envelope.signature.as_bytes())
        .map_err(|_| bad_signature())?
        .try_into()
        .map_err(|_| bad_signature())?;
    key.verify_strict(
        &signed_message(schema, &payload),
        &Signature::from_bytes(&signature),
    )
    .map_err(|_| bad_signature())?;
    Ok(Opened {
        payload,
        key_id: envelope.key_id,
    })
}

pub(crate) fn signed_message(schema: &str, payload: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(schema.len() + 1 + payload.len());
    message.extend_from_slice(schema.as_bytes());
    message.push(0);
    message.extend_from_slice(payload);
    message
}
