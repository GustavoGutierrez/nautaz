//! Spec 052 (C02, C04, C09): the sealed credential vault and TOTP codes.
//!
//! `<config>/credentials.json` (0600, written atomically) is one AES-256-GCM envelope
//! ([`CredentialsEnvelope`]) around the whole [`CredentialVault`]: names, origins, values,
//! recipes and notes are all inside the ciphertext. There is never a plain copy.
//!
//! **Key.** The vault reuses the per-user key of encrypted state files (spec 033, one item
//! in the Secret Service, [`StateKeyStore`]) through HKDF-SHA256 with a purpose label
//! ([`CREDENTIALS_KDF_INFO`]): no second keyring item to create, list or lose, while the
//! two uses never share an AES key (a state envelope cannot be opened as a vault or the
//! other way round). The envelope records the key id, so `state keyStatus` lists it, and
//! deleting it (`state keyDelete`, confirmed) leaves the vault unreadable with
//! `CREDENTIALS_UNAVAILABLE`, as the spec asks.
//!
//! **Last use.** `lastUsed` lives in a separate sidecar, `credentials-usage.json` (0600):
//! only names and times, which `credentials list` already shows to agents. Keeping it out
//! of the sealed document means the engine never needs the current key nor rewrites the
//! vault on every `login` (the vault is written only by the user's CLI or settings), and a
//! concurrent `login` cannot race a CLI edit into losing a credential.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nautaz_protocol::{
    CREDENTIALS_FORMAT, CREDENTIALS_KDF_INFO, CommandError, Credential, CredentialVault,
    CredentialsEnvelope, TotpAlgorithm, TotpConfig, credential_not_found, credentials_file_invalid,
    credentials_list_view, credentials_unavailable, hotp_truncate, parse_credential_vault,
    parse_credentials_envelope, totp_counter,
};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

use crate::state_key::StateKeyStore;

/// The sealed vault, in the Nautaz config folder.
pub const CREDENTIALS_FILE: &str = "credentials.json";
/// Names and last-use times only (never a value).
pub const USAGE_FILE: &str = "credentials-usage.json";
/// Format of the usage sidecar.
pub const USAGE_FORMAT: &str = "nautaz.credentials-usage/v1";
/// Largest vault file read.
pub const MAX_VAULT_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// The Nautaz config folder (`NAUTAZ_CONFIG_DIR` > `$XDG_CONFIG_HOME/nautaz` >
/// `~/.config/nautaz` > `%APPDATA%\nautaz`), as `cookies.json`.
pub fn config_dir(get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    crate::defaults::config_path(get).and_then(|path| path.parent().map(Path::to_path_buf))
}

/// C09: the TOTP code of `config` at `unix_seconds` (RFC 6238 over RFC 4226).
pub fn totp_code(
    config: &TotpConfig,
    unix_seconds: u64,
) -> Result<Zeroizing<String>, CommandError> {
    config.validate()?;
    let secret = Zeroizing::new(config.key()?);
    let algorithm = match config.algorithm {
        TotpAlgorithm::Sha1 => ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        TotpAlgorithm::Sha256 => ring::hmac::HMAC_SHA256,
        TotpAlgorithm::Sha512 => ring::hmac::HMAC_SHA512,
    };
    let key = ring::hmac::Key::new(algorithm, &secret);
    let counter = totp_counter(unix_seconds, config.period).to_be_bytes();
    let tag = ring::hmac::sign(&key, &counter);
    Ok(Zeroizing::new(hotp_truncate(tag.as_ref(), config.digits)))
}

/// HKDF output length for the 256-bit vault key.
struct VaultKeyLen;
impl ring::hkdf::KeyType for VaultKeyLen {
    fn len(&self) -> usize {
        32
    }
}

/// The AES key of the vault: HKDF-SHA256 of the per-user state key, salted with the
/// format and expanded with [`CREDENTIALS_KDF_INFO`].
pub fn derive_vault_key(state_key: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    let salt = ring::hkdf::Salt::new(ring::hkdf::HKDF_SHA256, CREDENTIALS_FORMAT.as_bytes());
    let info = [CREDENTIALS_KDF_INFO.as_bytes()];
    let mut out = Zeroizing::new([0u8; 32]);
    salt.extract(state_key)
        .expand(&info, VaultKeyLen)
        .and_then(|okm| okm.fill(&mut *out))
        .expect("HKDF-SHA256 expands 32 bytes");
    out
}

/// Seal a vault (the nonce must be unique for the key: random in [`CredentialStore::save`]).
pub fn seal_vault(
    vault: &CredentialVault,
    key_id: &str,
    state_key: &[u8; 32],
    nonce: [u8; 12],
    updated_at_unix_ms: u64,
    version: &str,
) -> CredentialsEnvelope {
    let mut envelope =
        CredentialsEnvelope::new(updated_at_unix_ms, version, key_id, &STANDARD.encode(nonce));
    let key = derive_vault_key(state_key);
    let sealing = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &*key).expect("32-byte key"));
    let mut buffer = Zeroizing::new(vault.to_bytes());
    sealing
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(envelope.aad()),
            &mut *buffer,
        )
        .expect("AES-GCM sealing of a bounded document");
    envelope.ciphertext = STANDARD.encode(&*buffer);
    envelope
}

/// Open a sealed vault with the state key it names (`CREDENTIALS_FILE_INVALID` when the
/// header or the ciphertext changed, or the key is another one).
pub fn open_vault(
    envelope: &CredentialsEnvelope,
    state_key: &[u8; 32],
) -> Result<CredentialVault, CommandError> {
    let nonce: [u8; 12] = STANDARD
        .decode(&envelope.encryption.nonce)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(credentials_file_invalid)?;
    let mut buffer = Zeroizing::new(
        STANDARD
            .decode(&envelope.ciphertext)
            .map_err(|_| credentials_file_invalid())?,
    );
    let key = derive_vault_key(state_key);
    let opening = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &*key).expect("32-byte key"));
    let plain = opening
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(envelope.aad()),
            &mut buffer,
        )
        .map_err(|_| credentials_file_invalid())?;
    parse_credential_vault(plain)
}

/// The key store answered with an error (no Secret Service, locked, platform).
fn keyring_unavailable(error: &CommandError) -> CommandError {
    // The key store names the cause in `details.reason` (its message talks about state
    // files).
    let cause = error
        .details
        .as_ref()
        .and_then(|details| details["reason"].as_str())
        .unwrap_or(&error.message);
    credentials_unavailable(&format!(
        "the system keyring could not provide the key ({cause})"
    ))
}

/// The vault on disk with its key store.
pub struct CredentialStore {
    dir: PathBuf,
    keys: Box<dyn StateKeyStore>,
    version: String,
}

impl CredentialStore {
    pub fn with_keys(dir: PathBuf, keys: Box<dyn StateKeyStore>, version: &str) -> Self {
        Self {
            dir,
            keys,
            version: version.into(),
        }
    }

    /// The user's vault: the config folder and the default key store (the Secret Service;
    /// in debug builds the `NAUTAZ_TEST_STATE_KEYRING` folder). Outside Linux there is no
    /// supported keyring yet (spec 034): `CREDENTIALS_UNAVAILABLE`.
    pub fn open_default(
        get: &dyn Fn(&str) -> Option<String>,
        version: &str,
    ) -> Result<Self, CommandError> {
        let (keys, source) = crate::state_key::default_store();
        if !cfg!(target_os = "linux") && source != "test-keyring" {
            return Err(credentials_unavailable(
                "the credential vault needs the Linux Secret Service; Windows and macOS keyrings come with spec 034",
            ));
        }
        let dir = config_dir(get).ok_or_else(|| {
            credentials_unavailable(
                "no NAUTAZ_CONFIG_DIR, XDG_CONFIG_HOME or HOME to keep the vault in",
            )
        })?;
        Ok(Self::with_keys(dir, keys, version))
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(CREDENTIALS_FILE)
    }

    pub fn usage_path(&self) -> PathBuf {
        self.dir.join(USAGE_FILE)
    }

    /// The vault (empty when there is no file yet; the keyring is not asked then).
    pub fn load(&self) -> Result<CredentialVault, CommandError> {
        let path = self.path();
        let bytes = match read_bounded(&path) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(CredentialVault::default()),
            Err(error) => {
                return Err(credentials_unavailable(&format!(
                    "cannot read {}: {error}",
                    path.display()
                )));
            }
        };
        let envelope = parse_credentials_envelope(&bytes)?;
        let id = &envelope.encryption.key_id;
        let key = self
            .keys
            .key(id)
            .map_err(|error| keyring_unavailable(&error))?
            .ok_or_else(|| {
                credentials_unavailable(&format!(
                    "the key {id} that sealed the vault is not in this user's keyring (it was deleted, or the file comes from another machine or account); remove {} and add the credentials again",
                    path.display()
                ))
            })?;
        open_vault(&envelope, &key)
    }

    /// Seal and write the whole vault atomically (0600; the folder 0700).
    pub fn save(&self, vault: &CredentialVault) -> Result<(), CommandError> {
        vault.validate()?;
        let (key_id, key) = self
            .keys
            .current_key()
            .map_err(|error| keyring_unavailable(&error))?;
        let mut nonce = [0u8; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| credentials_unavailable("the system random generator failed"))?;
        let envelope = seal_vault(
            vault,
            &key_id,
            &key,
            nonce,
            nautaz_protocol::unix_time_ms(),
            &self.version,
        );
        write_private(&self.dir, CREDENTIALS_FILE, &envelope.to_bytes()).map_err(|error| {
            credentials_unavailable(&format!("cannot write {}: {error}", self.path().display()))
        })
    }

    /// One credential by name (`CREDENTIAL_NOT_FOUND`).
    pub fn lookup(&self, name: &str) -> Result<Credential, CommandError> {
        self.load()?
            .get(name)
            .cloned()
            .ok_or_else(|| credential_not_found(name))
    }

    /// C04: `credentials list` (no values).
    pub fn list_view(&self) -> Result<Value, CommandError> {
        Ok(credentials_list_view(&self.load()?, &self.last_used()))
    }

    /// Last-use times by name (a missing or damaged sidecar only loses the times).
    pub fn last_used(&self) -> BTreeMap<String, u64> {
        read_bounded(&self.usage_path())
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<UsageFile>(&bytes).ok())
            .filter(|file| file.format == USAGE_FORMAT)
            .map(|file| file.last_used)
            .unwrap_or_default()
    }

    /// Record a use of `name` (the engine calls it after a `login`/`fill {credential}`).
    pub fn record_use(&self, name: &str, at_unix_ms: u64) -> Result<(), CommandError> {
        nautaz_protocol::validate_credential_name(name)?;
        let mut last_used = self.last_used();
        last_used.insert(name.to_string(), at_unix_ms);
        self.write_usage(last_used)
    }

    /// Drop the usage entry of a removed credential.
    pub fn forget_use(&self, name: &str) -> Result<(), CommandError> {
        let mut last_used = self.last_used();
        if last_used.remove(name).is_none() {
            return Ok(());
        }
        self.write_usage(last_used)
    }

    fn write_usage(&self, last_used: BTreeMap<String, u64>) -> Result<(), CommandError> {
        let file = UsageFile {
            format: USAGE_FORMAT.into(),
            last_used,
        };
        let mut bytes = serde_json::to_vec_pretty(&file).unwrap_or_default();
        bytes.push(b'\n');
        write_private(&self.dir, USAGE_FILE, &bytes).map_err(|error| {
            credentials_unavailable(&format!(
                "cannot write {}: {error}",
                self.usage_path().display()
            ))
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageFile {
    format: String,
    last_used: BTreeMap<String, u64>,
}

/// `Ok(None)` when the file does not exist.
fn read_bounded(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_VAULT_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_VAULT_FILE_BYTES {
        return Err(std::io::Error::other("the file is too large"));
    }
    Ok(Some(bytes))
}

/// Write `dir/name` atomically: a private temporary file (0600) renamed over it; the
/// folder is created 0700.
fn write_private(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    let mut suffix = [0u8; 6];
    let _ = SystemRandom::new().fill(&mut suffix);
    let suffix: String = suffix.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = dir.join(format!(".{name}.tmp-{}-{suffix}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let result = (|| {
        let mut file = options.open(&tmp)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, dir.join(name))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state_key::memory::MemoryStateKeys;
    use nautaz_protocol::{SecretText, TotpAlgorithm};
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    /// Shares one in-memory key store between the test and the vault.
    #[derive(Clone, Default)]
    struct SharedKeys(Rc<MemoryStateKeys>);
    impl StateKeyStore for SharedKeys {
        fn current_key(&self) -> Result<(String, crate::state_key::StateKey), CommandError> {
            self.0.current_key()
        }
        fn key(&self, id: &str) -> Result<Option<crate::state_key::StateKey>, CommandError> {
            self.0.key(id)
        }
        fn keys(&self) -> Result<Vec<nautaz_protocol::StateKeyInfo>, CommandError> {
            self.0.keys()
        }
        fn delete(&self, id: &str) -> Result<bool, CommandError> {
            self.0.delete(id)
        }
    }

    const PASSWORD: &str = "PLAIN-PASSWORD-VALUE";
    const USERNAME: &str = "admin-user@example.test";
    const TOTP_SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nautaz-credentials-{label}-{}-{}",
            std::process::id(),
            nautaz_protocol::unix_time_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn sample_vault() -> CredentialVault {
        let credential: Credential = serde_json::from_value(json!({
            "name": "staging-admin",
            "origins": ["https://staging.example.test"],
            "username": USERNAME,
            "password": PASSWORD,
            "totp": {"secret": TOTP_SECRET},
            "note": "QA-NOTE-TEXT",
            "recipe": {"password": {"selector": "#pw"}, "success": {"url": "/home"}}
        }))
        .unwrap();
        let mut vault = CredentialVault::default();
        vault.upsert(credential).unwrap();
        vault
    }

    fn store(dir: &Path, keys: &SharedKeys) -> CredentialStore {
        CredentialStore::with_keys(dir.to_path_buf(), Box::new(keys.clone()), "0.9.0")
    }

    #[test]
    fn c02_sealed_file_has_no_plaintext_value() {
        let dir = temp_dir("plain");
        let keys = SharedKeys::default();
        let vault = store(&dir, &keys);
        vault.save(&sample_vault()).unwrap();
        let bytes = std::fs::read(vault.path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        for value in [
            PASSWORD,
            USERNAME,
            TOTP_SECRET,
            "QA-NOTE-TEXT",
            "staging-admin",
            "staging.example.test",
            "#pw",
        ] {
            assert!(!text.contains(value), "{value} in the file");
        }
        assert!(text.contains(CREDENTIALS_FORMAT));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(vault.path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // No temporary file left behind.
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec![CREDENTIALS_FILE.to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn c02_opens_with_the_right_key() {
        let dir = temp_dir("roundtrip");
        let keys = SharedKeys::default();
        let vault = store(&dir, &keys);
        vault.save(&sample_vault()).unwrap();
        let loaded = vault.load().unwrap();
        let credential = loaded.get("staging-admin").unwrap();
        assert_eq!(credential.password.expose(), PASSWORD);
        assert_eq!(credential.username, USERNAME);
        assert_eq!(vault.lookup("staging-admin").unwrap().username, USERNAME);
        assert_eq!(
            vault.lookup("nope").unwrap_err().code,
            "CREDENTIAL_NOT_FOUND"
        );
        // Another user's key (same id) cannot open it.
        let other = SharedKeys::default();
        other.0.keys.borrow_mut().insert("k-1".into(), [9u8; 32]);
        let error = store(&dir, &other).load().unwrap_err();
        assert_eq!(error.code, "CREDENTIALS_FILE_INVALID");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn c02_missing_file_is_an_empty_vault_without_asking_the_keyring() {
        let dir = temp_dir("missing");
        let keys = SharedKeys(Rc::new(MemoryStateKeys {
            keys: RefCell::new(BTreeMap::new()),
            unavailable: Some("no Secret Service"),
        }));
        let vault = store(&dir, &keys);
        assert!(vault.load().unwrap().credentials.is_empty());
        assert_eq!(vault.list_view().unwrap()["count"], 0);
    }

    #[test]
    fn c02_no_keyring_is_unavailable_and_writes_nothing() {
        let dir = temp_dir("nokeyring");
        let keys = SharedKeys(Rc::new(MemoryStateKeys {
            keys: RefCell::new(BTreeMap::new()),
            unavailable: Some("no Secret Service"),
        }));
        let vault = store(&dir, &keys);
        let error = vault.save(&sample_vault()).unwrap_err();
        assert_eq!(error.code, "CREDENTIALS_UNAVAILABLE");
        assert!(
            error.details.unwrap()["reason"]
                .as_str()
                .unwrap()
                .contains("no Secret Service")
        );
        assert!(!vault.path().exists(), "never a plain fallback");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn c02_deleted_key_leaves_the_vault_unreadable_with_a_clear_error() {
        let dir = temp_dir("deleted");
        let keys = SharedKeys::default();
        let vault = store(&dir, &keys);
        vault.save(&sample_vault()).unwrap();
        assert!(keys.delete("k-1").unwrap());
        let error = vault.load().unwrap_err();
        assert_eq!(error.code, "CREDENTIALS_UNAVAILABLE");
        let reason = error.details.unwrap()["reason"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(
            reason.contains("k-1") && reason.contains("deleted"),
            "{reason}"
        );
        assert!(!error.message.contains(PASSWORD));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn c02_tampering_is_detected() {
        let dir = temp_dir("tamper");
        let keys = SharedKeys::default();
        let vault = store(&dir, &keys);
        vault.save(&sample_vault()).unwrap();
        let original = std::fs::read_to_string(vault.path()).unwrap();
        let mut envelope: Value = serde_json::from_str(&original).unwrap();
        // One byte of the ciphertext.
        let ciphertext = envelope["ciphertext"].as_str().unwrap().to_string();
        let flipped = if ciphertext.starts_with('A') {
            "B"
        } else {
            "A"
        };
        envelope["ciphertext"] = json!(format!("{flipped}{}", &ciphertext[1..]));
        std::fs::write(vault.path(), envelope.to_string()).unwrap();
        assert_eq!(vault.load().unwrap_err().code, "CREDENTIALS_FILE_INVALID");
        // A header field (authenticated as associated data).
        let mut envelope: Value = serde_json::from_str(&original).unwrap();
        envelope["updatedAt"] = json!("2030-01-01T00:00:00Z");
        std::fs::write(vault.path(), envelope.to_string()).unwrap();
        assert_eq!(vault.load().unwrap_err().code, "CREDENTIALS_FILE_INVALID");
        // Garbage.
        std::fs::write(vault.path(), "{}").unwrap();
        assert_eq!(vault.load().unwrap_err().code, "CREDENTIALS_FILE_INVALID");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn c02_vault_key_is_derived_not_the_state_key() {
        let state_key = [7u8; 32];
        let derived = derive_vault_key(&state_key);
        assert_ne!(*derived, state_key);
        assert_eq!(*derived, *derive_vault_key(&state_key), "deterministic");
        assert_ne!(*derived, *derive_vault_key(&[8u8; 32]));
        // A vault sealed with a key opens only with that key.
        let envelope = seal_vault(&sample_vault(), "k-1", &state_key, [3u8; 12], 0, "0.9.0");
        assert_eq!(envelope.encryption.key_id, "k-1");
        open_vault(&envelope, &state_key).unwrap();
        assert_eq!(
            open_vault(&envelope, &[8u8; 32]).unwrap_err().code,
            "CREDENTIALS_FILE_INVALID"
        );
    }

    #[test]
    fn c04_last_use_lives_in_a_sidecar_without_values() {
        let dir = temp_dir("usage");
        let keys = SharedKeys::default();
        let vault = store(&dir, &keys);
        vault.save(&sample_vault()).unwrap();
        assert!(vault.last_used().is_empty());
        vault
            .record_use("staging-admin", 1_800_000_000_000)
            .unwrap();
        assert_eq!(
            vault.last_used().get("staging-admin"),
            Some(&1_800_000_000_000)
        );
        let view = vault.list_view().unwrap();
        assert_eq!(view["credentials"][0]["lastUsedMs"], 1_800_000_000_000u64);
        let sidecar = std::fs::read_to_string(vault.usage_path()).unwrap();
        assert!(sidecar.contains(USAGE_FORMAT));
        for value in [PASSWORD, USERNAME, TOTP_SECRET, "QA-NOTE-TEXT"] {
            assert!(!sidecar.contains(value));
            assert!(!view.to_string().contains(value));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(vault.usage_path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        vault.forget_use("staging-admin").unwrap();
        assert!(vault.last_used().is_empty());
        // A damaged sidecar only loses the times.
        std::fs::write(vault.usage_path(), "not json").unwrap();
        assert!(vault.last_used().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn totp(seed: &[u8], algorithm: TotpAlgorithm, digits: u32) -> TotpConfig {
        // Encode the seed as base32 for the config.
        const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let mut out = String::new();
        let (mut bits, mut count) = (0u64, 0u32);
        for byte in seed {
            bits = (bits << 8) | u64::from(*byte);
            count += 8;
            while count >= 5 {
                count -= 5;
                out.push(ALPHABET[((bits >> count) & 31) as usize] as char);
            }
        }
        if count > 0 {
            out.push(ALPHABET[((bits << (5 - count)) & 31) as usize] as char);
        }
        TotpConfig {
            secret: SecretText::new(out),
            algorithm,
            digits,
            period: 30,
        }
    }

    #[test]
    fn c09_totp_matches_rfc6238_appendix_b() {
        let sha1 = totp(b"12345678901234567890", TotpAlgorithm::Sha1, 8);
        let sha256 = totp(
            b"12345678901234567890123456789012",
            TotpAlgorithm::Sha256,
            8,
        );
        let sha512 = totp(
            b"1234567890123456789012345678901234567890123456789012345678901234",
            TotpAlgorithm::Sha512,
            8,
        );
        let vectors: [(u64, &str, &str, &str); 6] = [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ];
        for (time, one, two, five) in vectors {
            assert_eq!(totp_code(&sha1, time).unwrap().as_str(), one, "sha1 {time}");
            assert_eq!(
                totp_code(&sha256, time).unwrap().as_str(),
                two,
                "sha256 {time}"
            );
            assert_eq!(
                totp_code(&sha512, time).unwrap().as_str(),
                five,
                "sha512 {time}"
            );
        }
    }

    #[test]
    fn c09_totp_default_six_digits_and_period() {
        let mut config: TotpConfig =
            serde_json::from_value(json!({"secret": TOTP_SECRET})).unwrap();
        assert_eq!(totp_code(&config, 59).unwrap().as_str(), "287082");
        config.period = 60;
        // t=59 is still counter 0 with 60 s periods.
        assert_eq!(
            totp_code(&config, 59).unwrap().as_str(),
            totp_code(&config, 0).unwrap().as_str()
        );
        config.secret = SecretText::new("not base32!");
        assert!(totp_code(&config, 59).is_err());
    }

    #[test]
    fn c02_config_dir_precedence() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.to_string())
            }
        };
        assert_eq!(
            config_dir(&env(&[("NAUTAZ_CONFIG_DIR", "/c"), ("HOME", "/h")])),
            Some(PathBuf::from("/c"))
        );
        // `XDG_CONFIG_HOME` must be absolute for the platform (`/x` is not on Windows).
        #[cfg(windows)]
        const XDG: &str = r"C:\x";
        #[cfg(not(windows))]
        const XDG: &str = "/x";
        assert_eq!(
            config_dir(&env(&[("XDG_CONFIG_HOME", XDG), ("HOME", "/h")])),
            Some(PathBuf::from(XDG).join("nautaz"))
        );
        assert_eq!(
            config_dir(&env(&[("HOME", "/h")])),
            Some(PathBuf::from("/h").join(".config/nautaz"))
        );
        assert_eq!(config_dir(&env(&[])), None);
    }
}
