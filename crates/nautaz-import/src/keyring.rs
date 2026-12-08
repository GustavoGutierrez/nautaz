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
    /// The secret that opens `browser`'s cookies: the `v11` password (Linux), the
    /// Keychain «Safe Storage» password (macOS) or the unprotected AES key of
    /// `<user_data_dir>/Local State` (Windows).
    fn password(
        &self,
        browser: BrowserKind,
        user_data_dir: &std::path::Path,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError>;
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
    fn password(
        &self,
        browser: BrowserKind,
        _user_data_dir: &std::path::Path,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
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
    fn password(
        &self,
        _browser: BrowserKind,
        _user_data_dir: &std::path::Path,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        Err(unavailable("the Secret Service only exists on Linux"))
    }
}

/// Spec 042-C: the system store of this platform — the Secret Service (Linux), the
/// Keychain (macOS, `security find-generic-password`) or DPAPI over `Local State`
/// (Windows). Secrets are zeroized and never logged.
pub struct SystemKeyring;

impl Keyring for SystemKeyring {
    #[allow(unreachable_code)]
    fn password(
        &self,
        browser: BrowserKind,
        user_data_dir: &std::path::Path,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        // Each platform uses one of the two.
        let _ = (&browser, &user_data_dir);
        #[cfg(target_os = "linux")]
        return SecretService.password(browser, user_data_dir);
        #[cfg(target_os = "macos")]
        return macos::keychain_password(browser);
        #[cfg(windows)]
        return windows::local_state_key(user_data_dir);
        Err(unavailable("no system key store is known on this system"))
    }
}

// Built on every Unix in tests (with a fake `security`) so the macOS path is checked here.
#[cfg(any(target_os = "macos", all(test, unix)))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod macos {
    use super::*;
    use std::process::{Command, Stdio};

    pub(super) fn keychain_password(
        browser: BrowserKind,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        keychain_password_with(std::path::Path::new("/usr/bin/security"), browser)
    }

    /// `security find-generic-password -w -s "<Name> Safe Storage" -a "<Name>"`: macOS may
    /// ask the person to allow it (bounded to 60 s). Exit 44 = no such item.
    pub(super) fn keychain_password_with(
        program: &std::path::Path,
        browser: BrowserKind,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        let (service, account) = crate::platform::keychain_item(browser);
        let mut child = Command::new(program)
            .args(["find-generic-password", "-w", "-s", service, "-a", account])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| unavailable(format!("cannot run security: {}", error.kind())))?;
        let mut stdout = child.stdout.take().expect("piped");
        let reader = std::thread::spawn(move || {
            let mut out = Zeroizing::new(Vec::new());
            let _ = std::io::Read::read_to_end(&mut stdout, &mut out);
            out
        });
        let started = std::time::Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() > std::time::Duration::from_secs(60) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(unavailable(
                        "the Keychain did not answer within 60 s (was the prompt allowed?)",
                    ));
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(error) => return Err(unavailable(format!("security: {}", error.kind()))),
            }
        };
        let mut out = reader.join().unwrap_or_default();
        match status.code() {
            Some(0) => {
                while out.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                    out.pop();
                }
                Ok((!out.is_empty()).then_some(out))
            }
            Some(44) => Ok(None),
            code => Err(unavailable(format!(
                "the Keychain refused the {service} item (security exit {code:?}); allow Nautaz when macOS asks"
            ))),
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData};

    /// The AES-256-GCM key of a user data dir: `Local State` → `DPAPI` blob → unprotected
    /// for the current Windows user. The app-bound key is never touched.
    pub(super) fn local_state_key(
        user_data_dir: &std::path::Path,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
        let state = match std::fs::read(user_data_dir.join("Local State")) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(unavailable(format!(
                    "cannot read Local State: {}",
                    error.kind()
                )));
            }
        };
        let mut blob = crate::platform::local_state_dpapi_blob(&state)?;
        let input = CRYPT_INTEGER_BLOB {
            cbData: blob.len() as u32,
            pbData: blob.as_mut_ptr(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: `input` points to `blob` for the whole call; on success DPAPI allocates
        // `output` with LocalAlloc, which is copied and then freed exactly once.
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                &mut output,
            )
        };
        zeroize::Zeroize::zeroize(&mut blob);
        if ok == 0 || output.pbData.is_null() {
            return Err(unavailable(
                "DPAPI could not unprotect the browser key (another Windows user's profile?)",
            ));
        }
        // SAFETY: DPAPI returned `cbData` bytes at `pbData`.
        let key = unsafe {
            let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let copy = Zeroizing::new(bytes.to_vec());
            zeroize::Zeroize::zeroize(bytes);
            LocalFree(output.pbData.cast());
            copy
        };
        Ok(Some(key))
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

#[cfg(all(test, unix))]
mod keychain_tests {
    use super::*;

    fn fake_security(dir: &std::path::Path, script: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("security");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    #[test]
    fn s042c_c06_keychain_reader_asks_the_exact_item_and_maps_exit_codes() {
        let tmp = crate::source::testutil::TempDir::new("keychain");
        let args = tmp.path().join("args");
        let ok = fake_security(
            tmp.path(),
            &format!("echo \"$@\" > '{}'; printf 'pa55\\n'", args.display()),
        );
        let secret = macos::keychain_password_with(&ok, BrowserKind::Edge)
            .unwrap()
            .unwrap();
        assert_eq!(secret.as_slice(), b"pa55");
        assert_eq!(
            std::fs::read_to_string(&args).unwrap().trim(),
            "find-generic-password -w -s Microsoft Edge Safe Storage -a Microsoft Edge"
        );
        let missing = fake_security(tmp.path(), "exit 44");
        assert!(
            macos::keychain_password_with(&missing, BrowserKind::Chrome)
                .unwrap()
                .is_none()
        );
        let denied = fake_security(tmp.path(), "exit 51");
        let error = macos::keychain_password_with(&denied, BrowserKind::Chrome).unwrap_err();
        assert_eq!(error.code, "COOKIE_KEYRING_UNAVAILABLE");
        assert!(
            error.message.contains("Chrome Safe Storage"),
            "{}",
            error.message
        );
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
            _user_data_dir: &std::path::Path,
        ) -> Result<Option<Zeroizing<Vec<u8>>>, CommandError> {
            self.calls.set(self.calls.get() + 1);
            if self.unavailable {
                return Err(unavailable("test: no Secret Service"));
            }
            Ok(self.passwords.get(&browser).cloned().map(Zeroizing::new))
        }
    }
}
