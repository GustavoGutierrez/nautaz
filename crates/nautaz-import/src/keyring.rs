//! `v11` passwords from the freedesktop Secret Service (gnome-keyring, KWallet bridge).
//!
//! Lookup per browser, in order: libsecret schema `chrome_libsecret_os_crypt_password_v2`
//! then `_v1` with `application=<app>`; then any item with `application=<app>`; then, for
//! browsers with a unique label (`Brave Safe Storage`, `Microsoft Edge Safe Storage`,
//! `Vivaldi Safe Storage`, `Chrome Safe Storage`), an item with that exact label.
//! `Chromium Safe Storage` is never matched by label: Electron apps (VS Code, Cursor…)
//! reuse it with their own `application`.
//!
//! The session uses the `plain` algorithm (the secret travels over the user's private
//! session bus, as with `secret-tool`). Secrets are zeroized and never logged.

use nautaz_protocol::{BrowserKind, CommandError};
use zeroize::Zeroizing;

/// Source of `v11` passwords (the real keyring, or a fixed map in tests).
pub trait Keyring {
    /// `Ok(None)`: the keyring answered but holds no entry for this browser.
    fn password(&self, browser: BrowserKind) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError>;
}

/// libsecret `application` attribute Chromium-family browsers store.
pub fn keyring_application(browser: BrowserKind) -> &'static str {
    match browser {
        BrowserKind::Chrome => "chrome",
        BrowserKind::Brave => "brave",
        BrowserKind::Chromium => "chromium",
        BrowserKind::Edge => "microsoft-edge",
        BrowserKind::Vivaldi => "vivaldi",
    }
}

/// Unique item label, when the browser has one.
pub fn keyring_label(browser: BrowserKind) -> Option<&'static str> {
    match browser {
        BrowserKind::Chrome => Some("Chrome Safe Storage"),
        BrowserKind::Brave => Some("Brave Safe Storage"),
        BrowserKind::Edge => Some("Microsoft Edge Safe Storage"),
        BrowserKind::Vivaldi => Some("Vivaldi Safe Storage"),
        BrowserKind::Chromium => None,
    }
}

pub fn unavailable(reason: impl Into<String>) -> CommandError {
    CommandError::new(
        "COOKIE_KEYRING_UNAVAILABLE",
        format!(
            "the system keyring (Secret Service) could not provide the browser key: {}",
            reason.into()
        ),
    )
}

/// The user's Secret Service over D-Bus (Linux).
pub struct SecretService;

#[cfg(target_os = "linux")]
impl Keyring for SecretService {
    fn password(&self, browser: BrowserKind) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        // D-Bus calls have no short default timeout; bound the whole lookup.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("nautaz-keyring".into())
            .spawn(move || {
                let _ = tx.send(linux::lookup(browser));
            })
            .map_err(|error| unavailable(error.to_string()))?;
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap_or_else(|_| Err(unavailable("timed out after 10 s")))
    }
}

#[cfg(not(target_os = "linux"))]
impl Keyring for SecretService {
    fn password(&self, _browser: BrowserKind) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        Err(unavailable("only the Linux Secret Service is supported"))
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::collections::HashMap;
    use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

    const DEST: &str = "org.freedesktop.secrets";
    const SERVICE_PATH: &str = "/org/freedesktop/secrets";
    const SERVICE: &str = "org.freedesktop.Secret.Service";
    const ITEM: &str = "org.freedesktop.Secret.Item";
    const SESSION: &str = "org.freedesktop.Secret.Session";
    const SCHEMAS: [&str; 2] = [
        "chrome_libsecret_os_crypt_password_v2",
        "chrome_libsecret_os_crypt_password_v1",
    ];

    type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);
    type Found = (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>);

    fn dbus(error: zbus::Error) -> CommandError {
        // The D-Bus error names the failure (no service, locked, denied); never a secret.
        unavailable(match error {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => other.to_string(),
        })
    }

    /// Runs on its own thread (see `SecretService::password`), so `block_on` never nests.
    pub(super) fn lookup(browser: BrowserKind) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        zbus::block_on(lookup_async(browser))
    }

    async fn label_of(connection: &Connection, item: &OwnedObjectPath) -> Option<String> {
        let proxy = Proxy::new(connection, DEST, item.as_str(), ITEM)
            .await
            .ok()?;
        proxy.get_property::<String>("Label").await.ok()
    }

    async fn lookup_async(
        browser: BrowserKind,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        let connection = Connection::session().await.map_err(dbus)?;
        let service = Proxy::new(&connection, DEST, SERVICE_PATH, SERVICE)
            .await
            .map_err(dbus)?;
        let app = keyring_application(browser);
        let mut searches: Vec<HashMap<&str, &str>> = SCHEMAS
            .iter()
            .map(|schema| HashMap::from([("xdg:schema", *schema), ("application", app)]))
            .collect();
        searches.push(HashMap::from([("application", app)]));
        let mut found: Option<OwnedObjectPath> = None;
        let mut locked_seen = false;
        for attributes in &searches {
            let (unlocked, locked): Found = service
                .call("SearchItems", &(attributes,))
                .await
                .map_err(dbus)?;
            locked_seen |= !locked.is_empty();
            if let Some(item) = unlocked.into_iter().next() {
                found = Some(item);
                break;
            }
        }
        if found.is_none()
            && let Some(label) = keyring_label(browser)
        {
            let empty: HashMap<&str, &str> = HashMap::new();
            let (unlocked, locked): Found =
                service.call("SearchItems", &(empty,)).await.map_err(dbus)?;
            for item in unlocked {
                if label_of(&connection, &item).await.as_deref() == Some(label) {
                    found = Some(item);
                    break;
                }
            }
            if found.is_none() {
                for item in &locked {
                    if label_of(&connection, item).await.as_deref() == Some(label) {
                        locked_seen = true;
                    }
                }
            }
        }
        let Some(item) = found else {
            if locked_seen {
                return Err(unavailable("the keyring is locked; unlock it and retry"));
            }
            return Ok(None);
        };
        let (_output, session): (OwnedVariant, OwnedObjectPath) = service
            .call("OpenSession", &("plain", Variant::from("")))
            .await
            .map_err(dbus)?;
        let secrets: Result<HashMap<OwnedObjectPath, Secret>, CommandError> = service
            .call("GetSecrets", &(vec![item.clone()], &session))
            .await
            .map_err(dbus);
        if let Ok(session_proxy) = Proxy::new(&connection, DEST, session.as_str(), SESSION).await {
            let _: Result<(), _> = session_proxy.call("Close", &()).await;
        }
        let mut secrets = secrets?;
        let secret = secrets
            .remove(&item)
            .map(|(_, _, value, _)| Zeroizing::new(value));
        // Wipe any other returned secret buffer promptly.
        for (_, (_, _, mut value, _)) in secrets {
            zeroize::Zeroize::zeroize(&mut value);
        }
        Ok(secret)
    }
}

#[cfg(test)]
pub(crate) mod fixed {
    use super::*;
    use std::collections::HashMap;

    /// Keyring with fixed passwords (tests).
    pub struct FixedKeyring {
        pub passwords: HashMap<BrowserKind, Vec<u8>>,
        pub unavailable: bool,
        pub calls: std::cell::Cell<u32>,
    }
    impl Keyring for FixedKeyring {
        fn password(
            &self,
            browser: BrowserKind,
        ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
            self.calls.set(self.calls.get() + 1);
            if self.unavailable {
                return Err(unavailable("test: no Secret Service"));
            }
            Ok(self.passwords.get(&browser).cloned().map(Zeroizing::new))
        }
    }
}
