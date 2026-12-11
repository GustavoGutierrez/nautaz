//! Spec 033 (R2): optional encryption of `nautaz.state` files with a key kept in the
//! freedesktop Secret Service.
//!
//! `state save {encrypt:true}` seals the whole `nautaz.state/v1` document with AES-256-GCM
//! (`ring`, already in the tree through rustls; no new crypto crate), a random 96-bit nonce
//! and the envelope header as associated data ([`StateEnvelope::aad`]). The 256-bit key is
//! random, created once per user on the first encrypted save and stored as one Secret
//! Service item (label [`KEY_LABEL`], attributes `xdg:schema` = [`KEY_SCHEMA`] and
//! `key-id`); the file records only its id. `load` looks the key up by that id:
//! no Secret Service, a locked keyring or an id unknown on this machine are
//! `STATE_KEY_UNAVAILABLE` with the cause; any change to the header or ciphertext is
//! `STATE_FILE_INVALID`. Key material never reaches `Debug`, errors, responses or logs.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nautaz_protocol::{
    CommandError, StateEnvelope, StateFile, StateKeyInfo, parse_state_file, state_file_invalid,
    state_key_delete_report, state_key_not_found, state_key_status_report, state_key_unavailable,
};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

/// Secret Service schema of the state key item.
pub const KEY_SCHEMA: &str = "com.nautaz.StateKey";
/// Label of the item in the user's keyring (Seahorse shows it).
pub const KEY_LABEL: &str = nautaz_protocol::STATE_KEY_LABEL;
/// Debug builds only: a folder of key files instead of the Secret Service (E2E on machines
/// without a keyring). Ignored in release builds.
pub const ENV_TEST_STATE_KEYRING: &str = "NAUTAZ_TEST_STATE_KEYRING";

/// A 256-bit key, wiped on drop.
pub type StateKey = Zeroizing<[u8; 32]>;

/// Where state keys live (the Secret Service, or a fake in tests).
pub trait StateKeyStore {
    /// The key new files are sealed with, created on first use: `(id, key)`.
    fn current_key(&self) -> Result<(String, StateKey), CommandError>;
    /// The key with this id; `Ok(None)` = the store answered and has no such key.
    fn key(&self, id: &str) -> Result<Option<StateKey>, CommandError>;
    /// Spec 039 (R2): the ids of the Nautaz state keys in the store (never the keys).
    fn keys(&self) -> Result<Vec<StateKeyInfo>, CommandError>;
    /// Spec 039 (R2): delete the key with this id; `Ok(false)` = no such key.
    fn delete(&self, id: &str) -> Result<bool, CommandError>;
}

/// Spec 039 (R2): `state keyStatus` — which state keys the user's keyring holds.
pub fn key_status(store: &dyn StateKeyStore, key_source: &str) -> serde_json::Value {
    state_key_status_report(key_source, store.keys())
}

/// Spec 039 (R2): `state keyDelete` (the protocol already demanded `confirm:true`).
pub fn delete_key(
    store: &dyn StateKeyStore,
    key_source: &str,
    key_id: &str,
) -> Result<serde_json::Value, CommandError> {
    if store.delete(key_id)? {
        Ok(state_key_delete_report(key_source, key_id))
    } else {
        Err(state_key_not_found(key_id))
    }
}

/// The store answered with an error while saving (`STATE_KEY_UNAVAILABLE`, no key id yet).
pub fn save_key_unavailable(reason: &str) -> CommandError {
    CommandError::new(
        "STATE_KEY_UNAVAILABLE",
        format!(
            "cannot encrypt the state file: the system keyring (Secret Service) could not provide a key: {reason}. Unlock the keyring, or save without encrypt"
        ),
    )
    .with_details(
        serde_json::json!({"keySource": nautaz_protocol::STATE_KEY_SOURCE, "reason": reason}),
    )
}

/// Seal `plain` (a `nautaz.state/v1` document) into an envelope. `nonce` must be unique
/// for the key (random in [`encrypt_state`]).
pub fn seal_state(
    plain: &[u8],
    key_id: &str,
    key: &[u8; 32],
    nonce: [u8; 12],
    created_at_unix_ms: u64,
    version: &str,
) -> StateEnvelope {
    let mut envelope =
        StateEnvelope::new(created_at_unix_ms, version, key_id, &STANDARD.encode(nonce));
    let sealing = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("32-byte key"));
    let mut buffer = Zeroizing::new(plain.to_vec());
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

/// Open an envelope with `key`: the plain document bytes, or `STATE_FILE_INVALID`.
pub fn open_state(
    envelope: &StateEnvelope,
    key: &[u8; 32],
) -> Result<Zeroizing<Vec<u8>>, CommandError> {
    let nonce: [u8; 12] = STANDARD
        .decode(&envelope.encryption.nonce)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(state_file_invalid)?;
    let mut buffer = Zeroizing::new(
        STANDARD
            .decode(&envelope.ciphertext)
            .map_err(|_| state_file_invalid())?,
    );
    let opening = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("32-byte key"));
    let plain = opening
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(envelope.aad()),
            &mut buffer,
        )
        .map_err(|_| state_file_invalid())?;
    Ok(Zeroizing::new(plain.to_vec()))
}

/// 32 random bytes from the system generator (a new key).
pub fn random_key() -> Result<StateKey, CommandError> {
    let mut key = Zeroizing::new([0u8; 32]);
    SystemRandom::new()
        .fill(&mut *key)
        .map_err(|_| save_key_unavailable("the system random generator failed"))?;
    Ok(key)
}

/// `state save {encrypt:true}`: the bytes of the encrypted file and the key id.
pub fn encrypt_state(
    file: &StateFile,
    store: &dyn StateKeyStore,
    created_at_unix_ms: u64,
    version: &str,
) -> Result<(Vec<u8>, String), CommandError> {
    let (key_id, key) = store.current_key()?;
    let mut nonce = [0u8; 12];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| save_key_unavailable("the system random generator failed"))?;
    let plain = Zeroizing::new(file.to_bytes());
    let envelope = seal_state(&plain, &key_id, &key, nonce, created_at_unix_ms, version);
    Ok((envelope.to_bytes(), key_id))
}

/// `state load` of an encrypted file: the key by id, authentication, then the v1 document.
pub fn decrypt_state(
    envelope: &StateEnvelope,
    store: &dyn StateKeyStore,
) -> Result<StateFile, CommandError> {
    let id = &envelope.encryption.key_id;
    let key = store.key(id)?.ok_or_else(|| {
        state_key_unavailable(
            id,
            "it is not in this user's Secret Service (the file was saved on another machine or account, or the key was deleted)",
        )
    })?;
    let plain = open_state(envelope, &key)?;
    // The sealed document must be a plain v1 file (never another envelope).
    parse_state_file(&plain)
}

/// A new key id: 32 random hex digits.
// Used by the Linux Secret Service store and the debug-only test keyring.
#[cfg(any(target_os = "linux", debug_assertions, test))]
fn new_key_id() -> Result<String, CommandError> {
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| save_key_unavailable("the system random generator failed"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

// Used by the Linux Secret Service store and the debug-only test keyring.
#[cfg(any(target_os = "linux", debug_assertions, test))]
fn key_from_bytes(bytes: &[u8]) -> Option<StateKey> {
    let key: [u8; 32] = bytes.try_into().ok()?;
    Some(Zeroizing::new(key))
}

/// The store the engine uses: the Secret Service, or (debug builds only, for E2E on
/// machines without a keyring) the folder named by [`ENV_TEST_STATE_KEYRING`]. Returns
/// the store and its name (`secret-service` | `test-keyring`).
pub fn default_store() -> (Box<dyn StateKeyStore>, &'static str) {
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os(ENV_TEST_STATE_KEYRING).filter(|dir| !dir.is_empty()) {
        return (
            Box::new(test_keyring::FolderStateKeys {
                dir: std::path::PathBuf::from(dir),
            }),
            "test-keyring",
        );
    }
    (
        Box::new(SecretServiceStateKeys),
        nautaz_protocol::STATE_KEY_SOURCE,
    )
}

/// Debug builds only: keys as files in a folder (`<id>.key`, `current`), 0600. The folder
/// name `unavailable` simulates a missing Secret Service.
#[cfg(debug_assertions)]
pub mod test_keyring {
    use super::*;
    use nautaz_protocol::valid_state_key_id;
    use std::path::PathBuf;

    pub struct FolderStateKeys {
        pub dir: PathBuf,
    }
    impl FolderStateKeys {
        fn check(&self) -> Result<(), String> {
            if self
                .dir
                .file_name()
                .is_some_and(|name| name == "unavailable")
            {
                return Err("test keyring: simulated missing Secret Service".into());
            }
            Ok(())
        }
        fn read(&self, id: &str) -> Option<StateKey> {
            let text =
                Zeroizing::new(std::fs::read_to_string(self.dir.join(format!("{id}.key"))).ok()?);
            let bytes: Option<Vec<u8>> = (0..text.trim().len())
                .step_by(2)
                .map(|i| u8::from_str_radix(text.trim().get(i..i + 2)?, 16).ok())
                .collect();
            key_from_bytes(&Zeroizing::new(bytes?))
        }
    }
    fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        std::io::Write::write_all(&mut options.open(path)?, text.as_bytes())
    }
    impl StateKeyStore for FolderStateKeys {
        fn current_key(&self) -> Result<(String, StateKey), CommandError> {
            self.check()
                .map_err(|reason| save_key_unavailable(&reason))?;
            if let Ok(id) = std::fs::read_to_string(self.dir.join("current"))
                && let Some(key) = self.read(id.trim())
            {
                return Ok((id.trim().to_string(), key));
            }
            let id = new_key_id()?;
            let key = random_key()?;
            let hex = Zeroizing::new(key.iter().map(|b| format!("{b:02x}")).collect::<String>());
            std::fs::create_dir_all(&self.dir)
                .and_then(|_| write_private(&self.dir.join(format!("{id}.key")), &hex))
                .and_then(|_| write_private(&self.dir.join("current"), &id))
                .map_err(|error| save_key_unavailable(&format!("test keyring: {error}")))?;
            Ok((id, key))
        }
        fn key(&self, id: &str) -> Result<Option<StateKey>, CommandError> {
            self.check()
                .map_err(|reason| state_key_unavailable(id, &reason))?;
            Ok(self.read(id))
        }
        fn keys(&self) -> Result<Vec<StateKeyInfo>, CommandError> {
            self.check()
                .map_err(|reason| CommandError::new("STATE_KEY_UNAVAILABLE", reason))?;
            let current = std::fs::read_to_string(self.dir.join("current")).unwrap_or_default();
            let mut keys: Vec<StateKeyInfo> = std::fs::read_dir(&self.dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    let id = name.strip_suffix(".key")?;
                    valid_state_key_id(id).then(|| StateKeyInfo {
                        key_id: id.to_string(),
                        current: id == current.trim(),
                    })
                })
                .collect();
            keys.sort_by(|a, b| b.current.cmp(&a.current).then(a.key_id.cmp(&b.key_id)));
            Ok(keys)
        }
        fn delete(&self, id: &str) -> Result<bool, CommandError> {
            self.check()
                .map_err(|reason| state_key_unavailable(id, &reason))?;
            if !valid_state_key_id(id) {
                return Ok(false);
            }
            let path = self.dir.join(format!("{id}.key"));
            if !path.is_file() {
                return Ok(false);
            }
            std::fs::remove_file(&path)
                .map_err(|error| state_key_unavailable(id, &format!("test keyring: {error}")))?;
            let current = self.dir.join("current");
            if std::fs::read_to_string(&current).is_ok_and(|text| text.trim() == id) {
                let _ = std::fs::remove_file(current);
            }
            Ok(true)
        }
    }
}

/// The user's Secret Service over D-Bus (Linux): one item per user holds the key.
pub struct SecretServiceStateKeys;

#[cfg(target_os = "linux")]
impl SecretServiceStateKeys {
    /// D-Bus calls have no short default timeout; bound each lookup (as `keyring.rs`).
    fn bounded<T: Send + 'static>(
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("nautaz-state-key".into())
            .spawn(move || {
                let _ = tx.send(work());
            })
            .map_err(|error| error.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap_or_else(|_| Err("the Secret Service did not answer within 10 s".into()))
    }
}

#[cfg(target_os = "linux")]
impl StateKeyStore for SecretServiceStateKeys {
    fn current_key(&self) -> Result<(String, StateKey), CommandError> {
        Self::bounded(|| zbus::block_on(secret_service::current()))
            .map_err(|reason| save_key_unavailable(&reason))
    }
    fn key(&self, id: &str) -> Result<Option<StateKey>, CommandError> {
        let owned = id.to_string();
        Self::bounded(move || zbus::block_on(secret_service::lookup(&owned)))
            .map_err(|reason| state_key_unavailable(id, &reason))
    }
    fn keys(&self) -> Result<Vec<StateKeyInfo>, CommandError> {
        Self::bounded(|| zbus::block_on(secret_service::list()))
            .map_err(|reason| CommandError::new("STATE_KEY_UNAVAILABLE", reason))
    }
    fn delete(&self, id: &str) -> Result<bool, CommandError> {
        let owned = id.to_string();
        Self::bounded(move || zbus::block_on(secret_service::delete(&owned)))
            .map_err(|reason| state_key_unavailable(id, &reason))
    }
}

#[cfg(not(target_os = "linux"))]
impl StateKeyStore for SecretServiceStateKeys {
    fn current_key(&self) -> Result<(String, StateKey), CommandError> {
        Err(save_key_unavailable(
            "only the Linux Secret Service is supported",
        ))
    }
    fn key(&self, id: &str) -> Result<Option<StateKey>, CommandError> {
        Err(state_key_unavailable(
            id,
            "only the Linux Secret Service is supported",
        ))
    }
    fn keys(&self) -> Result<Vec<StateKeyInfo>, CommandError> {
        Err(CommandError::new(
            "STATE_KEY_UNAVAILABLE",
            "only the Linux Secret Service is supported",
        ))
    }
    fn delete(&self, id: &str) -> Result<bool, CommandError> {
        Err(state_key_unavailable(
            id,
            "only the Linux Secret Service is supported",
        ))
    }
}

#[cfg(target_os = "linux")]
mod secret_service {
    use super::*;
    use std::collections::HashMap;
    use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

    const DEST: &str = "org.freedesktop.secrets";
    const SERVICE_PATH: &str = "/org/freedesktop/secrets";
    const DEFAULT_COLLECTION: &str = "/org/freedesktop/secrets/aliases/default";
    const SERVICE: &str = "org.freedesktop.Secret.Service";
    const COLLECTION: &str = "org.freedesktop.Secret.Collection";
    const ITEM: &str = "org.freedesktop.Secret.Item";
    const SESSION: &str = "org.freedesktop.Secret.Session";
    const KEY_ID: &str = "key-id";

    type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);
    type Found = (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>);

    fn dbus(error: zbus::Error) -> String {
        // The D-Bus error names the failure (no service, locked, denied); never a secret.
        match error {
            zbus::Error::MethodError(name, _, _) => format!("D-Bus {name}"),
            other => other.to_string(),
        }
    }

    struct Service {
        connection: Connection,
        proxy: Proxy<'static>,
    }

    async fn service() -> Result<Service, String> {
        let connection = Connection::session()
            .await
            .map_err(|error| format!("no session bus: {}", dbus(error)))?;
        let proxy = Proxy::new(&connection, DEST, SERVICE_PATH, SERVICE)
            .await
            .map_err(dbus)?;
        Ok(Service { connection, proxy })
    }

    async fn search(service: &Service, attributes: HashMap<&str, &str>) -> Result<Found, String> {
        service
            .proxy
            .call("SearchItems", &(attributes,))
            .await
            .map_err(|error| format!("the Secret Service is not available ({})", dbus(error)))
    }

    async fn open_session(service: &Service) -> Result<OwnedObjectPath, String> {
        let (_output, session): (OwnedVariant, OwnedObjectPath) = service
            .proxy
            .call("OpenSession", &("plain", Variant::from("")))
            .await
            .map_err(dbus)?;
        Ok(session)
    }

    async fn close_session(service: &Service, session: &OwnedObjectPath) {
        if let Ok(proxy) = Proxy::new(&service.connection, DEST, session.as_str(), SESSION).await {
            let _: Result<(), _> = proxy.call("Close", &()).await;
        }
    }

    async fn secret_of(
        service: &Service,
        item: &OwnedObjectPath,
    ) -> Result<Option<StateKey>, String> {
        let session = open_session(service).await?;
        let secrets: Result<HashMap<OwnedObjectPath, Secret>, String> = service
            .proxy
            .call("GetSecrets", &(vec![item.clone()], &session))
            .await
            .map_err(dbus);
        close_session(service, &session).await;
        let mut secrets = secrets?;
        let key = secrets
            .remove(item)
            .and_then(|(_, _, value, _)| key_from_bytes(&Zeroizing::new(value)));
        for (_, (_, _, mut value, _)) in secrets {
            zeroize::Zeroize::zeroize(&mut value);
        }
        Ok(key)
    }

    async fn key_id_of(service: &Service, item: &OwnedObjectPath) -> Option<String> {
        let proxy = Proxy::new(&service.connection, DEST, item.as_str(), ITEM)
            .await
            .ok()?;
        let attributes: HashMap<String, String> = proxy.get_property("Attributes").await.ok()?;
        attributes.get(KEY_ID).cloned()
    }

    pub(super) async fn lookup(id: &str) -> Result<Option<StateKey>, String> {
        let service = service().await?;
        let (unlocked, locked) = search(
            &service,
            HashMap::from([("xdg:schema", KEY_SCHEMA), (KEY_ID, id)]),
        )
        .await?;
        match unlocked.first() {
            Some(item) => secret_of(&service, item)
                .await?
                .map(Some)
                .ok_or_else(|| "the stored key is not 32 bytes".into()),
            None if !locked.is_empty() => Err("the keyring is locked; unlock it and retry".into()),
            None => Ok(None),
        }
    }

    /// Spec 039 (R2): the ids of the unlocked Nautaz key items; the first valid one is the
    /// key [`current`] seals with.
    pub(super) async fn list() -> Result<Vec<StateKeyInfo>, String> {
        let service = service().await?;
        let (unlocked, locked) =
            search(&service, HashMap::from([("xdg:schema", KEY_SCHEMA)])).await?;
        if unlocked.is_empty() && !locked.is_empty() {
            return Err("the keyring is locked; unlock it and retry".into());
        }
        let mut keys: Vec<StateKeyInfo> = Vec::new();
        for item in &unlocked {
            if let Some(id) = key_id_of(&service, item).await
                && nautaz_protocol::valid_state_key_id(&id)
            {
                keys.push(StateKeyInfo {
                    current: keys.is_empty(),
                    key_id: id,
                });
            }
        }
        Ok(keys)
    }

    /// Spec 039 (R2): delete the item(s) holding this key id. A keyring that wants an
    /// interactive prompt is refused (Nautaz never shows one): delete it in Seahorse.
    pub(super) async fn delete(id: &str) -> Result<bool, String> {
        let service = service().await?;
        let (unlocked, locked) = search(
            &service,
            HashMap::from([("xdg:schema", KEY_SCHEMA), (KEY_ID, id)]),
        )
        .await?;
        if unlocked.is_empty() {
            if !locked.is_empty() {
                return Err("the keyring is locked; unlock it and retry".into());
            }
            return Ok(false);
        }
        for item in &unlocked {
            let proxy = Proxy::new(&service.connection, DEST, item.as_str(), ITEM)
                .await
                .map_err(dbus)?;
            let prompt: OwnedObjectPath = proxy
                .call("Delete", &())
                .await
                .map_err(|error| format!("cannot delete the key item ({})", dbus(error)))?;
            if prompt.as_str() != "/" {
                return Err(format!(
                    "the keyring asks for a confirmation Nautaz does not show; delete the item \"{KEY_LABEL}\" with Seahorse"
                ));
            }
        }
        Ok(true)
    }

    pub(super) async fn current() -> Result<(String, StateKey), String> {
        let service = service().await?;
        let (unlocked, locked) =
            search(&service, HashMap::from([("xdg:schema", KEY_SCHEMA)])).await?;
        for item in &unlocked {
            if let Some(id) = key_id_of(&service, item).await
                && nautaz_protocol::valid_state_key_id(&id)
                && let Some(key) = secret_of(&service, item).await?
            {
                return Ok((id, key));
            }
        }
        if !locked.is_empty() {
            return Err("the keyring is locked; unlock it and retry".into());
        }
        // First encrypted save of this user: a new random key in the default collection.
        let id = new_key_id().map_err(|error| error.message)?;
        let key = random_key().map_err(|error| error.message)?;
        let collection = Proxy::new(&service.connection, DEST, DEFAULT_COLLECTION, COLLECTION)
            .await
            .map_err(dbus)?;
        let session = open_session(&service).await?;
        let attributes: HashMap<String, String> = HashMap::from([
            ("xdg:schema".to_string(), KEY_SCHEMA.to_string()),
            ("application".to_string(), "nautaz".to_string()),
            (KEY_ID.to_string(), id.clone()),
        ]);
        let mut properties: HashMap<&str, Variant> = HashMap::new();
        properties.insert(
            "org.freedesktop.Secret.Item.Label",
            Variant::from(KEY_LABEL),
        );
        properties.insert(
            "org.freedesktop.Secret.Item.Attributes",
            Variant::from(attributes),
        );
        let secret: Secret = (
            session.clone(),
            Vec::new(),
            key.to_vec(),
            "application/octet-stream".to_string(),
        );
        let created: Result<(OwnedObjectPath, OwnedObjectPath), String> = collection
            .call("CreateItem", &(properties, secret, false))
            .await
            .map_err(|error| format!("cannot create the key item ({})", dbus(error)));
        close_session(&service, &session).await;
        let (item, _prompt) = created?;
        if item.as_str() == "/" {
            return Err("the default keyring is locked; unlock it and retry".into());
        }
        Ok((id, key))
    }
}

#[cfg(test)]
pub(crate) mod memory {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// In-memory key store (tests).
    #[derive(Default)]
    pub struct MemoryStateKeys {
        pub keys: RefCell<BTreeMap<String, [u8; 32]>>,
        pub unavailable: Option<&'static str>,
    }
    impl StateKeyStore for MemoryStateKeys {
        fn current_key(&self) -> Result<(String, StateKey), CommandError> {
            if let Some(reason) = self.unavailable {
                return Err(save_key_unavailable(reason));
            }
            let mut keys = self.keys.borrow_mut();
            if keys.is_empty() {
                keys.insert("k-1".into(), [7u8; 32]);
            }
            let (id, key) = keys.iter().next().unwrap();
            Ok((id.clone(), Zeroizing::new(*key)))
        }
        fn key(&self, id: &str) -> Result<Option<StateKey>, CommandError> {
            if let Some(reason) = self.unavailable {
                return Err(state_key_unavailable(id, reason));
            }
            Ok(self.keys.borrow().get(id).map(|key| Zeroizing::new(*key)))
        }
        fn keys(&self) -> Result<Vec<StateKeyInfo>, CommandError> {
            if let Some(reason) = self.unavailable {
                return Err(CommandError::new("STATE_KEY_UNAVAILABLE", reason));
            }
            Ok(self
                .keys
                .borrow()
                .keys()
                .enumerate()
                .map(|(index, id)| StateKeyInfo {
                    key_id: id.clone(),
                    current: index == 0,
                })
                .collect())
        }
        fn delete(&self, id: &str) -> Result<bool, CommandError> {
            if let Some(reason) = self.unavailable {
                return Err(state_key_unavailable(id, reason));
            }
            Ok(self.keys.borrow_mut().remove(id).is_some())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::memory::MemoryStateKeys;
    use super::*;
    use nautaz_protocol::{
        STATE_FORMAT, STATE_FORMAT_ENCRYPTED, StateCookie, StateDocument, StateItem, StateOrigin,
        StateSameSite, parse_state_document,
    };

    fn sample() -> StateFile {
        StateFile::new(
            1_796_551_200_000,
            "0.3.0",
            vec![StateCookie {
                name: "sid".into(),
                value: "COOKIE-SECRET-VALUE".into(),
                domain: ".tienda.example.test".into(),
                path: "/".into(),
                expires: None,
                http_only: true,
                secure: true,
                same_site: StateSameSite::Lax,
            }],
            vec![StateOrigin {
                origin: "https://tienda.example.test".into(),
                local_storage: vec![StateItem {
                    name: "auth_token".into(),
                    value: "STORAGE-SECRET-VALUE".into(),
                }],
            }],
        )
    }

    #[test]
    fn s033_r2_seal_and_open_roundtrip_with_authenticated_header() {
        let key = [42u8; 32];
        let plain = sample().to_bytes();
        let envelope = seal_state(&plain, "k-1", &key, [1u8; 12], 1_796_551_200_000, "0.3.0");
        assert_eq!(envelope.format, STATE_FORMAT_ENCRYPTED);
        assert_eq!(envelope.encryption.key_id, "k-1");
        assert_eq!(envelope.encryption.nonce, "AQEBAQEBAQEBAQEB");
        let bytes = envelope.to_bytes();
        let text = String::from_utf8(bytes.clone()).unwrap();
        // Nothing of the document is readable in the file.
        for secret in [
            "COOKIE-SECRET-VALUE",
            "STORAGE-SECRET-VALUE",
            "sid",
            "auth_token",
            "tienda",
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        let StateDocument::Encrypted(parsed) = parse_state_document(&bytes).unwrap() else {
            panic!("not an envelope")
        };
        assert_eq!(*open_state(&parsed, &key).unwrap(), plain);
        // Wrong key, any header change or any ciphertext change: STATE_FILE_INVALID.
        assert_eq!(
            open_state(&parsed, &[0u8; 32]).unwrap_err().code,
            "STATE_FILE_INVALID"
        );
        let mut header = parsed.clone();
        header.created_at = "2030-01-01T00:00:00Z".into();
        assert_eq!(
            open_state(&header, &key).unwrap_err().code,
            "STATE_FILE_INVALID"
        );
        let mut version = parsed.clone();
        version.nautaz_version = "0.0.1".into();
        assert_eq!(
            open_state(&version, &key).unwrap_err().code,
            "STATE_FILE_INVALID"
        );
        let mut flipped = parsed.clone();
        let mut raw: Vec<char> = flipped.ciphertext.chars().collect();
        raw[0] = if raw[0] == 'A' { 'B' } else { 'A' };
        flipped.ciphertext = raw.into_iter().collect();
        assert_eq!(
            open_state(&flipped, &key).unwrap_err().code,
            "STATE_FILE_INVALID"
        );
        let mut short = parsed.clone();
        short.ciphertext = "AAAA".into();
        assert_eq!(
            open_state(&short, &key).unwrap_err().code,
            "STATE_FILE_INVALID"
        );
        // Errors carry no key material or plaintext.
        let error = open_state(&flipped, &key).unwrap_err();
        assert!(!error.message.contains("COOKIE-SECRET-VALUE"));
    }

    #[test]
    fn s033_r2_encrypt_and_decrypt_through_the_key_store() {
        let store = MemoryStateKeys::default();
        let file = sample();
        let (bytes, key_id) = encrypt_state(&file, &store, 1_796_551_200_000, "0.3.0").unwrap();
        assert_eq!(key_id, "k-1");
        // Two saves never reuse a nonce.
        let (again, _) = encrypt_state(&file, &store, 1_796_551_200_000, "0.3.0").unwrap();
        assert_ne!(bytes, again);
        let StateDocument::Encrypted(envelope) = parse_state_document(&bytes).unwrap() else {
            panic!()
        };
        assert_eq!(decrypt_state(&envelope, &store).unwrap(), file);
        // A key unknown on this machine: STATE_KEY_UNAVAILABLE naming the id and the cause.
        let elsewhere = MemoryStateKeys::default();
        elsewhere.keys.borrow_mut().insert("k-2".into(), [9u8; 32]);
        let error = decrypt_state(&envelope, &elsewhere).unwrap_err();
        assert_eq!(error.code, "STATE_KEY_UNAVAILABLE");
        assert!(error.message.contains("k-1"), "{}", error.message);
        assert!(error.message.contains("not in"), "{}", error.message);
        // No Secret Service: the same code with that cause, on load and on save.
        let down = MemoryStateKeys {
            unavailable: Some("no Secret Service on the session bus"),
            ..Default::default()
        };
        let error = decrypt_state(&envelope, &down).unwrap_err();
        assert_eq!(error.code, "STATE_KEY_UNAVAILABLE");
        assert!(
            error.message.contains("no Secret Service"),
            "{}",
            error.message
        );
        let error = encrypt_state(&file, &down, 0, "0.3.0").unwrap_err();
        assert_eq!(error.code, "STATE_KEY_UNAVAILABLE");
        // The same id with a different key (key replaced): authentication fails.
        let replaced = MemoryStateKeys::default();
        replaced.keys.borrow_mut().insert("k-1".into(), [8u8; 32]);
        assert_eq!(
            decrypt_state(&envelope, &replaced).unwrap_err().code,
            "STATE_FILE_INVALID"
        );
        // An envelope wrapping another envelope (or anything not v1) is refused.
        let key = store.key("k-1").unwrap().unwrap();
        let nested = seal_state(&bytes, "k-1", &key, [3u8; 12], 0, "0.3.0");
        assert_eq!(
            decrypt_state(&nested, &store).unwrap_err().code,
            "STATE_FORMAT"
        );
        assert_eq!(STATE_FORMAT, "nautaz.state/v1");
    }
}

#[cfg(test)]
mod key_management {
    use super::memory::MemoryStateKeys;
    use super::*;
    use nautaz_protocol::{StateDocument, StateFile, parse_state_document};

    fn file() -> StateFile {
        StateFile::new(1_796_551_200_000, "0.3.0", vec![], vec![])
    }

    #[test]
    fn s039_r2_status_lists_ids_and_delete_makes_files_unreadable() {
        let store = MemoryStateKeys::default();
        // No key yet: available, nothing present.
        let report = key_status(&store, "test-keyring");
        assert_eq!(report["available"], true);
        assert_eq!(report["present"], false);
        let (bytes, key_id) = encrypt_state(&file(), &store, 0, "0.3.0").unwrap();
        let report = key_status(&store, "test-keyring");
        assert_eq!(report["present"], true);
        assert_eq!(report["current"], key_id.as_str());
        assert_eq!(report["keys"][0]["keyId"], key_id.as_str());
        // The report never carries key material.
        let text = report.to_string();
        assert!(!text.contains("0707070707"), "{text}");
        // Deleting an id the store does not hold: STATE_KEY_NOT_FOUND, nothing removed.
        let error = delete_key(&store, "test-keyring", "k-404").unwrap_err();
        assert_eq!(error.code, "STATE_KEY_NOT_FOUND");
        assert_eq!(store.keys.borrow().len(), 1);
        // Deleting the key: the report names the consequence and the file no longer opens.
        let deleted = delete_key(&store, "test-keyring", &key_id).unwrap();
        assert_eq!(deleted["deleted"], true);
        assert_eq!(deleted["keyId"], key_id.as_str());
        let StateDocument::Encrypted(envelope) = parse_state_document(&bytes).unwrap() else {
            panic!()
        };
        assert_eq!(
            decrypt_state(&envelope, &store).unwrap_err().code,
            "STATE_KEY_UNAVAILABLE"
        );
        assert_eq!(key_status(&store, "test-keyring")["present"], false);
        // A keyring that does not answer: status reports it, delete fails with the cause.
        let down = MemoryStateKeys {
            unavailable: Some("no Secret Service on the session bus"),
            ..Default::default()
        };
        let report = key_status(&down, "secret-service");
        assert_eq!(report["available"], false);
        assert!(
            report["reason"]
                .as_str()
                .unwrap()
                .contains("no Secret Service")
        );
        assert_eq!(
            delete_key(&down, "secret-service", "k-1").unwrap_err().code,
            "STATE_KEY_UNAVAILABLE"
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn s039_r2_test_keyring_lists_and_deletes_its_key_files() {
        let dir = std::env::temp_dir().join(format!(
            "nautaz-s039-keyring-{}-{}",
            std::process::id(),
            new_key_id().unwrap()
        ));
        let store = test_keyring::FolderStateKeys { dir: dir.clone() };
        assert_eq!(store.keys().unwrap(), vec![]);
        let (first, _) = store.current_key().unwrap();
        assert_eq!(
            store.keys().unwrap(),
            vec![nautaz_protocol::StateKeyInfo {
                key_id: first.clone(),
                current: true
            }]
        );
        assert!(!store.delete("0000").unwrap());
        assert!(store.delete(&first).unwrap());
        assert!(!dir.join(format!("{first}.key")).exists());
        assert!(!dir.join("current").exists());
        assert!(store.key(&first).unwrap().is_none());
        // The next encrypted save makes a new key.
        let (second, _) = store.current_key().unwrap();
        assert_ne!(first, second);
        // A path-like id never reaches the file system.
        assert!(!store.delete("../current").unwrap());
        assert!(dir.join("current").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// Manual check against the user's real Secret Service (creates the Nautaz key item once):
/// `cargo test -p nautaz-import s033_real_secret_service -- --ignored`.
#[cfg(all(test, target_os = "linux"))]
mod real {
    use super::*;

    #[test]
    #[ignore = "touches the user's real keyring"]
    fn s033_real_secret_service_roundtrip() {
        let store = SecretServiceStateKeys;
        let (id, key) = store.current_key().unwrap();
        assert!(nautaz_protocol::valid_state_key_id(&id));
        let again = store.key(&id).unwrap().unwrap();
        assert_eq!(*again, *key);
        assert!(store.key("0000-not-a-key").unwrap().is_none());
        let (same, _) = store.current_key().unwrap();
        assert_eq!(same, id);
        // Spec 039: listing is read-only (delete is never tried on the real keyring).
        assert!(store.keys().unwrap().iter().any(|key| key.key_id == id));
    }
}
