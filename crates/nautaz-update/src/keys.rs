//! ed25519 key files and key ids.
//!
//! Key file (JSON): `{"schema":"nautaz.update.key/v1","kind":"public"|"secret","keyId":..,"key":<base64>}`.
//! `key` is the 32-byte public key or the 32-byte secret seed. Secret files are created with
//! mode 0600 and never overwritten. The repository holds no private key: tests and the E2E
//! generate throwaway keys at run time.

use crate::{Result, UpdateError, io_error};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const KEY_SCHEMA: &str = "nautaz.update.key/v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeyFile {
    pub schema: String,
    pub kind: String,
    pub key_id: String,
    pub key: String,
}

/// Key id: first 16 hex chars of sha256(public key). It only selects a key; the signature is
/// always checked against the selected key.
pub fn key_id(key: &VerifyingKey) -> String {
    let digest = Sha256::digest(key.as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// New signing key from the OS CSPRNG.
pub fn generate() -> Result<SigningKey> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed)
        .map_err(|e| UpdateError::new("KEY_GENERATION_FAILED", format!("getrandom: {e}")))?;
    Ok(SigningKey::from_bytes(&seed))
}

pub fn public_key_file(key: &VerifyingKey) -> KeyFile {
    KeyFile {
        schema: KEY_SCHEMA.into(),
        kind: "public".into(),
        key_id: key_id(key),
        key: STANDARD.encode(key.as_bytes()),
    }
}

pub fn secret_key_file(key: &SigningKey) -> KeyFile {
    KeyFile {
        schema: KEY_SCHEMA.into(),
        kind: "secret".into(),
        key_id: key_id(&key.verifying_key()),
        key: STANDARD.encode(key.to_bytes()),
    }
}

fn decode_32(text: &str, what: &str) -> Result<[u8; 32]> {
    let bytes = STANDARD
        .decode(text.trim())
        .map_err(|e| UpdateError::new("KEY_INVALID", format!("{what}: bad base64: {e}")))?;
    bytes
        .try_into()
        .map_err(|_| UpdateError::new("KEY_INVALID", format!("{what}: expected 32 bytes")))
}

fn parse_key_file(text: &str, kind: &str) -> Result<[u8; 32]> {
    let file: KeyFile = serde_json::from_str(text)
        .map_err(|e| UpdateError::new("KEY_INVALID", format!("key file: {e}")))?;
    if file.schema != KEY_SCHEMA {
        return Err(UpdateError::new(
            "KEY_INVALID",
            format!("unknown key schema {:?}", file.schema),
        ));
    }
    if file.kind != kind {
        return Err(UpdateError::new(
            "KEY_INVALID",
            format!("expected a {kind} key, got {:?}", file.kind),
        ));
    }
    decode_32(&file.key, "key file")
}

/// Public key from a key file's text or from inline base64 (32 bytes).
pub fn parse_public(text: &str) -> Result<VerifyingKey> {
    let bytes = if text.trim_start().starts_with('{') {
        parse_key_file(text, "public")?
    } else {
        decode_32(text, "public key")?
    };
    VerifyingKey::from_bytes(&bytes)
        .map_err(|e| UpdateError::new("KEY_INVALID", format!("public key: {e}")))
}

pub fn parse_secret(text: &str) -> Result<SigningKey> {
    Ok(SigningKey::from_bytes(&parse_key_file(text, "secret")?))
}

/// `--pubkey` value: a path to a key file if it exists, otherwise inline base64.
pub fn load_public(spec: &str) -> Result<VerifyingKey> {
    let path = Path::new(spec);
    if path.is_file() {
        let text = std::fs::read_to_string(path)
            .map_err(|e| io_error("KEY_INVALID", &format!("read {spec}"), e))?;
        parse_public(&text)
    } else {
        parse_public(spec)
    }
}

pub fn load_secret(path: &Path) -> Result<SigningKey> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| io_error("KEY_INVALID", &format!("read {}", path.display()), e))?;
    parse_secret(&text)
}

/// Write `<prefix>.pub.json` and `<prefix>.key.json` (0600, never overwritten).
pub fn write_keypair(
    prefix: &Path,
    key: &SigningKey,
) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    let public_path = prefix.with_file_name(format!("{}.pub.json", file_stem(prefix)));
    let secret_path = prefix.with_file_name(format!("{}.key.json", file_stem(prefix)));
    write_new(&secret_path, &secret_key_file(key), true)?;
    write_new(&public_path, &public_key_file(&key.verifying_key()), false)?;
    Ok((public_path, secret_path))
}

fn file_stem(prefix: &Path) -> String {
    prefix
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "nautaz-update".into())
}

fn write_new(path: &Path, file: &KeyFile, secret: bool) -> Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if secret { 0o600 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = secret;
    let mut handle = options
        .open(path)
        .map_err(|e| io_error("KEY_WRITE_FAILED", &format!("create {}", path.display()), e))?;
    let text = serde_json::to_string_pretty(file).expect("key file serializes");
    handle
        .write_all(format!("{text}\n").as_bytes())
        .map_err(|e| io_error("KEY_WRITE_FAILED", &format!("write {}", path.display()), e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn f46_key_files_round_trip_and_keep_kinds_apart() {
        let key = generate().unwrap();
        let public = serde_json::to_string(&public_key_file(&key.verifying_key())).unwrap();
        let secret = serde_json::to_string(&secret_key_file(&key)).unwrap();
        assert_eq!(parse_public(&public).unwrap(), key.verifying_key());
        assert_eq!(parse_secret(&secret).unwrap().to_bytes(), key.to_bytes());
        assert_eq!(
            parse_public(&public_key_file(&key.verifying_key()).key).unwrap(),
            key.verifying_key()
        );
        assert_eq!(parse_public(&secret).unwrap_err().code, "KEY_INVALID");
        assert_eq!(parse_secret(&public).unwrap_err().code, "KEY_INVALID");
        assert_eq!(parse_public("AAAA").unwrap_err().code, "KEY_INVALID");
        assert_eq!(key_id(&key.verifying_key()).len(), 16);
    }

    #[test]
    fn f46_keypair_files_are_new_and_secret_is_private() {
        let dir = TempDir::new("keys");
        let key = generate().unwrap();
        let (public, secret) = write_keypair(&dir.path().join("release"), &key).unwrap();
        assert!(public.ends_with("release.pub.json"));
        assert_eq!(load_secret(&secret).unwrap().to_bytes(), key.to_bytes());
        assert_eq!(
            load_public(public.to_str().unwrap()).unwrap(),
            key.verifying_key()
        );
        let again = write_keypair(&dir.path().join("release"), &key).unwrap_err();
        assert_eq!(again.code, "KEY_WRITE_FAILED");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }
}
