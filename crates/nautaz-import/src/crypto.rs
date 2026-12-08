//! Chromium `os_crypt` (shared by every encrypted profile store).
//!
//! - Linux `v10`: AES-128-CBC with the key PBKDF2-HMAC-SHA1(`"peanuts"`, `"saltysalt"`, 1, 16).
//! - Linux `v11`: same derivation, password from the Secret Service (`<Name> Safe Storage`).
//! - macOS `v10` (spec 042-C): same cipher, password from the Keychain, 1003 iterations.
//! - CBC IV: 16 spaces; PKCS#7 padding.
//! - Windows `v10` (spec 042-C): AES-256-GCM, 12-byte nonce after the prefix, 16-byte tag
//!   at the end, key from `Local State` (DPAPI). `v20` is app-bound: never opened here.
//! - Cookie DB `meta.version >= 24`: the plaintext starts with SHA-256(host_key), verified
//!   and stripped (a mismatch means the row was copied between hosts or the key is wrong).
//!
//! Keys live in zeroized buffers and are never printed.

use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub const V10_PASSWORD: &[u8] = b"peanuts";
const SALT: &[u8] = b"saltysalt";
const IV: [u8; 16] = [b' '; 16];
/// First cookie DB version whose values carry the SHA-256 of the host key.
pub const HOST_HASH_DB_VERSION: i64 = 24;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

/// A derived AES-128 key (zeroized on drop, never printed).
#[derive(Clone)]
pub struct Key(Zeroizing<[u8; 16]>);
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key([redacted])")
    }
}
impl Key {
    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// PBKDF2-HMAC-SHA1(password, "saltysalt", 1 iteration, 16 bytes).
pub fn derive_key(password: &[u8]) -> Key {
    derive_key_iterations(password, 1)
}

/// PBKDF2-HMAC-SHA1(password, "saltysalt", `iterations`, 16 bytes) (macOS: 1003).
pub fn derive_key_iterations(password: &[u8], iterations: u32) -> Key {
    let mut key = Zeroizing::new([0u8; 16]);
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, SALT, iterations, key.as_mut());
    Key(key)
}

/// A Windows AES-256-GCM cookie key (zeroized on drop, never printed).
#[derive(Clone)]
pub struct GcmKey(Zeroizing<[u8; 32]>);
impl std::fmt::Debug for GcmKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GcmKey([redacted])")
    }
}
impl GcmKey {
    /// The unprotected `os_crypt` key; `None` unless it is exactly 32 bytes.
    pub fn from_slice(bytes: &[u8]) -> Option<Self> {
        let array: [u8; 32] = bytes.try_into().ok()?;
        Some(Self(Zeroizing::new(array)))
    }
}

const GCM_NONCE: usize = 12;
const GCM_TAG: usize = 16;

/// Encryption scheme of one stored value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    V10,
    V11,
    /// Windows app-bound encryption (Chrome 127+): only the browser's service opens it.
    V20,
}
pub fn scheme_of(encrypted: &[u8]) -> Option<Scheme> {
    match encrypted.get(..3) {
        Some(b"v10") => Some(Scheme::V10),
        Some(b"v11") => Some(Scheme::V11),
        Some(b"v20") => Some(Scheme::V20),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecryptError {
    /// Not `v10`/`v11` (for example a Windows DPAPI or a newer app-bound value).
    UnknownScheme,
    /// Bad length, padding or key.
    Failed,
    /// The SHA-256 prefix does not match the row's host key.
    HashMismatch,
    /// Windows `v20`: app-bound, only the browser itself can open it (never attempted).
    AppBound,
}
impl DecryptError {
    pub fn reason(self) -> &'static str {
        match self {
            Self::UnknownScheme | Self::Failed => "decryptFailed",
            Self::HashMismatch => "hashMismatch",
            Self::AppBound => "appBound",
        }
    }
}

/// Strip and check the v24 host hash, then decode UTF-8.
fn finish_plain(
    plain: &[u8],
    host_key: &str,
    db_version: i64,
) -> Result<Zeroizing<String>, DecryptError> {
    let plain = if db_version >= HOST_HASH_DB_VERSION {
        if plain.len() < 32 {
            return Err(DecryptError::HashMismatch);
        }
        let (hash, rest) = plain.split_at(32);
        if hash != Sha256::digest(host_key.as_bytes()).as_slice() {
            return Err(DecryptError::HashMismatch);
        }
        rest
    } else {
        plain
    };
    std::str::from_utf8(plain)
        .map(|text| Zeroizing::new(text.to_string()))
        .map_err(|_| DecryptError::Failed)
}

/// Windows: decrypt one `v10`/`v11` value with the AES-256-GCM key of `Local State`.
/// `v20` is app-bound and reported as such without trying.
pub fn decrypt_gcm_value(
    encrypted: &[u8],
    key: &GcmKey,
    host_key: &str,
    db_version: i64,
) -> Result<Zeroizing<String>, DecryptError> {
    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
    match scheme_of(encrypted) {
        Some(Scheme::V20) => return Err(DecryptError::AppBound),
        Some(Scheme::V10 | Scheme::V11) => {}
        None => return Err(DecryptError::UnknownScheme),
    }
    let body = &encrypted[3..];
    if body.len() < GCM_NONCE + GCM_TAG {
        return Err(DecryptError::Failed);
    }
    let (nonce, sealed) = body.split_at(GCM_NONCE);
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| DecryptError::Failed)?;
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, key.0.as_ref()).map_err(|_| DecryptError::Failed)?,
    );
    let mut buffer = Zeroizing::new(sealed.to_vec());
    let plain = key
        .open_in_place(nonce, Aad::empty(), &mut buffer)
        .map_err(|_| DecryptError::Failed)?;
    finish_plain(plain, host_key, db_version)
}

/// Decrypt one `encrypted_value` with the key of its scheme (`v10` or `v11`).
pub fn decrypt_value(
    encrypted: &[u8],
    key: &Key,
    host_key: &str,
    db_version: i64,
) -> Result<Zeroizing<String>, DecryptError> {
    if !matches!(scheme_of(encrypted), Some(Scheme::V10 | Scheme::V11)) {
        return Err(DecryptError::UnknownScheme);
    }
    let body = &encrypted[3..];
    if body.is_empty() || !body.len().is_multiple_of(16) {
        return Err(DecryptError::Failed);
    }
    let mut buffer = Zeroizing::new(body.to_vec());
    let plain = Aes128CbcDec::new(key.bytes().into(), &IV.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buffer)
        .map_err(|_| DecryptError::Failed)?;
    finish_plain(plain, host_key, db_version)
}

/// Test/fixture helper: encrypt like Chromium does (used by unit tests).
#[cfg(test)]
pub fn encrypt_value(
    plain: &str,
    key: &Key,
    scheme: Scheme,
    host_key: &str,
    db_version: i64,
) -> Vec<u8> {
    use aes::cipher::BlockEncryptMut;
    type Enc = cbc::Encryptor<aes::Aes128>;
    let mut data = Vec::new();
    if db_version >= HOST_HASH_DB_VERSION {
        data.extend_from_slice(&Sha256::digest(host_key.as_bytes()));
    }
    data.extend_from_slice(plain.as_bytes());
    let len = data.len();
    data.resize(len + 16 - len % 16, 0);
    let cipher = Enc::new(key.bytes().into(), &IV.into())
        .encrypt_padded_mut::<Pkcs7>(&mut data, len)
        .expect("buffer has room for padding")
        .to_vec();
    let mut out = match scheme {
        Scheme::V10 => b"v10".to_vec(),
        Scheme::V11 => b"v11".to_vec(),
        Scheme::V20 => b"v20".to_vec(),
    };
    out.extend_from_slice(&cipher);
    out
}

/// Test/fixture helper: encrypt like Chromium on Windows (AES-256-GCM, `v10`).
#[cfg(test)]
pub fn encrypt_gcm_value(
    plain: &str,
    key: &[u8; 32],
    nonce: [u8; 12],
    host_key: &str,
    db_version: i64,
) -> Vec<u8> {
    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
    let mut data = Vec::new();
    if db_version >= HOST_HASH_DB_VERSION {
        data.extend_from_slice(&Sha256::digest(host_key.as_bytes()));
    }
    data.extend_from_slice(plain.as_bytes());
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).unwrap());
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut data)
        .unwrap();
    let mut out = b"v10".to_vec();
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s042c_c06_mac_v10_uses_the_keychain_password_with_1003_iterations() {
        let mac = derive_key_iterations(b"keychain-secret", crate::platform::MAC_ITERATIONS);
        let encrypted = encrypt_value("mac=1", &mac, Scheme::V10, ".a.test", 24);
        assert_eq!(
            decrypt_value(&encrypted, &mac, ".a.test", 24)
                .unwrap()
                .as_str(),
            "mac=1"
        );
        // The Linux derivation (one iteration) of the same password does not open it.
        let linux = derive_key(b"keychain-secret");
        assert!(decrypt_value(&encrypted, &linux, ".a.test", 24).is_err());
    }

    #[test]
    fn s042c_c06_windows_v10_is_aes_256_gcm_and_v20_is_never_attempted() {
        let raw = [7u8; 32];
        let key = GcmKey::from_slice(&raw).unwrap();
        assert_eq!(format!("{key:?}"), "GcmKey([redacted])");
        assert!(GcmKey::from_slice(&raw[..31]).is_none());
        for version in [23, 24] {
            let encrypted = encrypt_gcm_value("win=1", &raw, [3; 12], ".a.test", version);
            assert_eq!(
                decrypt_gcm_value(&encrypted, &key, ".a.test", version)
                    .unwrap()
                    .as_str(),
                "win=1"
            );
        }
        let encrypted = encrypt_gcm_value("win=1", &raw, [3; 12], ".a.test", 24);
        let wrong = GcmKey::from_slice(&[8u8; 32]).unwrap();
        assert_eq!(
            decrypt_gcm_value(&encrypted, &wrong, ".a.test", 24).unwrap_err(),
            DecryptError::Failed
        );
        assert_eq!(
            decrypt_gcm_value(&encrypted, &key, ".b.test", 24).unwrap_err(),
            DecryptError::HashMismatch
        );
        let mut tampered = encrypted.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(decrypt_gcm_value(&tampered, &key, ".a.test", 24).is_err());
        let mut app_bound = encrypted.clone();
        app_bound[..3].copy_from_slice(b"v20");
        assert_eq!(
            decrypt_gcm_value(&app_bound, &key, ".a.test", 24).unwrap_err(),
            DecryptError::AppBound
        );
        assert_eq!(DecryptError::AppBound.reason(), "appBound");
        assert_eq!(
            decrypt_gcm_value(b"v10short", &key, "a", 24).unwrap_err(),
            DecryptError::Failed
        );
        // A CBC key never opens v20 either.
        assert_eq!(
            decrypt_value(&app_bound, &derive_key(V10_PASSWORD), ".a.test", 24).unwrap_err(),
            DecryptError::UnknownScheme
        );
    }

    #[test]
    fn s017_v10_key_is_pbkdf2_of_peanuts() {
        // Known Chromium value: PBKDF2-HMAC-SHA1("peanuts", "saltysalt", 1, 16).
        let key = derive_key(V10_PASSWORD);
        assert_eq!(
            key.bytes(),
            &[
                0xfd, 0x62, 0x1f, 0xe5, 0xa2, 0xb4, 0x02, 0x53, 0x9d, 0xfa, 0x14, 0x7c, 0xa9, 0x27,
                0x27, 0x78
            ]
        );
        assert_eq!(format!("{key:?}"), "Key([redacted])");
    }

    #[test]
    fn s017_v10_round_trip_with_and_without_host_hash() {
        let key = derive_key(V10_PASSWORD);
        for version in [23, 24] {
            let encrypted = encrypt_value("abc=1;x", &key, Scheme::V10, ".gumroad.com", version);
            assert_eq!(scheme_of(&encrypted), Some(Scheme::V10));
            let plain = decrypt_value(&encrypted, &key, ".gumroad.com", version).unwrap();
            assert_eq!(plain.as_str(), "abc=1;x");
        }
    }

    #[test]
    fn s017_v11_uses_the_keyring_password() {
        let keyring = derive_key(b"synthetic-keyring-secret");
        let encrypted = encrypt_value("session", &keyring, Scheme::V11, "a.com", 24);
        assert_eq!(scheme_of(&encrypted), Some(Scheme::V11));
        assert_eq!(
            decrypt_value(&encrypted, &keyring, "a.com", 24)
                .unwrap()
                .as_str(),
            "session"
        );
        // The v10 key cannot open it.
        let wrong = derive_key(V10_PASSWORD);
        assert!(decrypt_value(&encrypted, &wrong, "a.com", 24).is_err());
    }

    #[test]
    fn s017_v24_host_hash_mismatch_is_detected() {
        let key = derive_key(V10_PASSWORD);
        let encrypted = encrypt_value("v", &key, Scheme::V10, ".a.com", 24);
        assert_eq!(
            decrypt_value(&encrypted, &key, ".b.com", 24).unwrap_err(),
            DecryptError::HashMismatch
        );
        assert_eq!(DecryptError::HashMismatch.reason(), "hashMismatch");
    }

    #[test]
    fn s017_garbage_is_rejected_without_panicking() {
        let key = derive_key(V10_PASSWORD);
        assert_eq!(
            decrypt_value(b"", &key, "a", 24).unwrap_err(),
            DecryptError::UnknownScheme
        );
        assert_eq!(
            decrypt_value(b"v20abcd", &key, "a", 24).unwrap_err(),
            DecryptError::UnknownScheme
        );
        assert_eq!(
            decrypt_value(b"v10abc", &key, "a", 24).unwrap_err(),
            DecryptError::Failed
        );
        assert_eq!(
            decrypt_value(
                &[
                    b'v', b'1', b'0', 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
                ],
                &key,
                "a",
                24
            )
            .unwrap_err()
            .reason(),
            "decryptFailed"
        );
    }
}
