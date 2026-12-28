//! Spec 044-A «Informes»: the system file chooser behind «Buscar…» (logo fields).
//!
//! Never on the UI thread: finding which chooser the machine has and every dialog run on
//! a worker thread that hands its answer back through a channel and wakes the window.
//! Order: the XDG Desktop Portal (`org.freedesktop.portal.FileChooser.OpenFile` over
//! D-Bus with the `zbus` 6 already in the tree; the `Request` object path is derived from
//! the `handle_token`, so the `Response` signal is subscribed before the call), then
//! `zenity`, then `kdialog` (spawned with argv, no shell). One dialog at a time; it can
//! be closed from the window (`Request.Close` or killing the dialog). Pure decisions live
//! in [`crate::file_chooser_model`] (TDD).

use crate::file_chooser_model::{self as model, Backend, Outcome, Request};
use eframe::egui;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

/// How the open dialog is closed from the window.
#[derive(Default)]
enum CloseHandle {
    #[default]
    None,
    #[cfg(all(unix, not(target_os = "macos")))]
    Portal(zbus::Connection, String, Arc<portal::Cancel>),
    Child(Arc<Mutex<std::process::Child>>),
}

type Closer = Arc<Mutex<CloseHandle>>;

/// The dialog in progress.
struct Open {
    field: String,
    brand: Option<String>,
    rx: Receiver<Outcome>,
    closer: Closer,
}

/// What the chooser of the window knows and runs.
#[derive(Default)]
pub(crate) struct Chooser {
    /// `None` while the machine is checked; then the chooser (if any).
    backend: Option<Option<Backend>>,
    probe: Option<Receiver<Option<Backend>>>,
    open: Option<Open>,
}

impl std::fmt::Debug for Chooser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chooser")
            .field("backend", &self.backend)
            .field("open", &self.open.as_ref().map(|o| &o.field))
            .finish()
    }
}

/// A finished dialog: the field it was for, the brand it was asked for, the answer.
pub(crate) struct Answer {
    pub field: String,
    pub brand: Option<String>,
    pub outcome: Outcome,
}

impl Chooser {
    /// Starts checking the machine once (worker thread).
    pub(crate) fn probe(&mut self, ctx: &egui::Context) {
        if self.backend.is_some() || self.probe.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("nautaz-chooser-probe".into())
            .spawn(move || {
                let preference =
                    model::parse_preference(std::env::var("NAUTAZ_FILE_CHOOSER").ok().as_deref());
                let offer = match preference {
                    model::Preference::Off => model::Offer::default(),
                    _ => model::Offer {
                        portal: portal_available(),
                        zenity: on_path("zenity"),
                        kdialog: on_path("kdialog"),
                    },
                };
                let _ = tx.send(model::choose_backend(preference, offer));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.probe = Some(rx),
            Err(_) => self.backend = Some(None),
        }
    }

    /// `None` while checking; `Some(None)` when there is no chooser.
    pub(crate) fn backend(&self) -> Option<Option<Backend>> {
        self.backend
    }

    /// Field whose dialog is open.
    pub(crate) fn open_field(&self) -> Option<&str> {
        self.open.as_ref().map(|o| o.field.as_str())
    }

    /// Opens the chooser for `field` (false if busy or there is none).
    pub(crate) fn open(
        &mut self,
        ctx: &egui::Context,
        field: &str,
        brand: Option<String>,
        request: Request,
    ) -> bool {
        let Some(Some(backend)) = self.backend else {
            return false;
        };
        if self.open.is_some() {
            return false;
        }
        let (tx, rx) = mpsc::channel();
        let closer: Closer = Arc::default();
        let worker_closer = closer.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("nautaz-chooser".into())
            .spawn(move || {
                let outcome = run(backend, &request, &worker_closer);
                *worker_closer.lock().unwrap() = CloseHandle::None;
                let _ = tx.send(outcome);
                ctx.request_repaint();
            });
        if spawned.is_err() {
            return false;
        }
        self.open = Some(Open {
            field: field.to_owned(),
            brand,
            rx,
            closer,
        });
        true
    }

    /// The finished probe and dialog, if any (call once per frame).
    pub(crate) fn poll(&mut self) -> Option<Answer> {
        if let Some(rx) = &self.probe {
            match rx.try_recv() {
                Ok(backend) => {
                    self.backend = Some(backend);
                    self.probe = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.backend = Some(None);
                    self.probe = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let open = self.open.as_ref()?;
        let outcome = match open.rx.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Outcome::Failed("chooser thread ended".into()),
        };
        let open = self.open.take()?;
        Some(Answer {
            field: open.field,
            brand: open.brand,
            outcome,
        })
    }

    /// Closes the open dialog (its answer arrives as a cancel). Never blocks the window.
    pub(crate) fn close(&mut self) -> bool {
        let Some(open) = &self.open else {
            return false;
        };
        let handle = std::mem::take(&mut *open.closer.lock().unwrap());
        match handle {
            CloseHandle::None => false,
            #[cfg(all(unix, not(target_os = "macos")))]
            CloseHandle::Portal(connection, path, cancel) => {
                // `Request.Close` emits no `Response`: the waiting worker is woken too.
                let _ = std::thread::Builder::new()
                    .name("nautaz-chooser-close".into())
                    .spawn(move || {
                        portal::close(&connection, &path);
                        cancel.fire();
                    });
                true
            }
            CloseHandle::Child(child) => child.lock().unwrap().kill().is_ok(),
        }
    }
}

impl Drop for Chooser {
    /// A dialog never outlives the window (a portal request also ends with the
    /// connection; a `zenity`/`kdialog` process would not).
    fn drop(&mut self) {
        self.close();
    }
}

fn run(backend: Backend, request: &Request, closer: &Closer) -> Outcome {
    match backend {
        #[cfg(all(unix, not(target_os = "macos")))]
        Backend::Portal => portal::open(request, closer),
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        Backend::Portal => Outcome::Failed("no portal on this platform".into()),
        Backend::Zenity => dialog("zenity", model::zenity_args(request), closer),
        Backend::Kdialog => dialog("kdialog", model::kdialog_args(request), closer),
    }
}

/// Runs `zenity`/`kdialog` with argv and waits (polling, so it can be killed).
fn dialog(program: &str, args: Vec<std::ffi::OsString>, closer: &Closer) -> Outcome {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => return Outcome::Failed(format!("{program}: {error}")),
    };
    let mut stdout = child.stdout.take();
    let child = Arc::new(Mutex::new(child));
    *closer.lock().unwrap() = CloseHandle::Child(child.clone());
    // The answer is one short line; read it while waiting (a full pipe never blocks).
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(stdout) = stdout.as_mut() {
            let _ = stdout.take(64 * 1024).read_to_end(&mut out);
        }
        out
    });
    let status = loop {
        match child.lock().unwrap().try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let out = reader.join().unwrap_or_default();
    match status {
        Some(status) => model::dialog_outcome(status.code(), &out),
        None => Outcome::Failed(format!("{program}: wait failed")),
    }
}

/// An executable file named `program` in `PATH`.
fn on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(program);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(&candidate)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            candidate.is_file()
        }
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn portal_available() -> bool {
    portal::available()
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn portal_available() -> bool {
    false
}

/// Where the chooser starts (see [`model::start_folder`]).
pub(crate) fn start_folder(current: &str) -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let pictures = home.as_ref().and_then(|home| {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        let dirs = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
        model::pictures_dir(&dirs, home)
    });
    model::start_folder(current, pictures, |p| p.is_dir())
}

#[cfg(all(unix, not(target_os = "macos")))]
mod portal {
    use super::{CloseHandle, Closer};
    use crate::file_chooser_model::{self as model, Outcome, Request};
    use std::collections::HashMap;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::task::{Poll, Waker};
    use zbus::proxy::{Builder, CacheProperties};
    use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

    const DEST: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
    const REQUEST: &str = "org.freedesktop.portal.Request";

    /// Closed from the window: the worker stops waiting for a `Response`.
    #[derive(Default)]
    pub(crate) struct Cancel {
        fired: AtomicBool,
        waker: Mutex<Option<Waker>>,
    }

    impl Cancel {
        pub(crate) fn fire(&self) {
            self.fired.store(true, Ordering::SeqCst);
            if let Some(waker) = self.waker.lock().unwrap().take() {
                waker.wake();
            }
        }
    }

    async fn proxy<'a>(
        connection: &Connection,
        path: &'a str,
        interface: &'a str,
    ) -> zbus::Result<Proxy<'a>> {
        Builder::<Proxy>::new(connection)
            .destination(DEST)
            .path(path)
            .interface(interface)
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    /// The portal answers for the file chooser (its `version` property; starting the
    /// service on demand if it is activatable).
    pub(super) fn available() -> bool {
        zbus::block_on(async {
            let connection = Connection::session().await.ok()?;
            let chooser = proxy(&connection, PATH, CHOOSER).await.ok()?;
            chooser.get_property::<u32>("version").await.ok()
        })
        .is_some()
    }

    pub(super) fn close(connection: &Connection, path: &str) {
        let _ = zbus::block_on(async {
            let request = proxy(connection, path, REQUEST).await?;
            request.call::<_, _, ()>("Close", &()).await
        });
    }

    pub(super) fn open(request: &Request, closer: &Closer) -> Outcome {
        match zbus::block_on(open_async(request, closer)) {
            Ok(outcome) => outcome,
            Err(error) => Outcome::Failed(match error {
                zbus::Error::MethodError(name, _, _) => name.to_string(),
                other => other.to_string(),
            }),
        }
    }

    /// The next `Response`, or `None` once the window closed the request.
    async fn next(
        stream: &mut zbus::proxy::SignalStream<'_>,
        cancel: &Cancel,
    ) -> Option<zbus::Message> {
        use futures_core::Stream;
        std::future::poll_fn(|cx| {
            *cancel.waker.lock().unwrap() = Some(cx.waker().clone());
            if cancel.fired.load(Ordering::SeqCst) {
                return Poll::Ready(None);
            }
            Pin::new(&mut *stream).poll_next(cx)
        })
        .await
    }

    async fn open_async(request: &Request, closer: &Closer) -> zbus::Result<Outcome> {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let connection = Connection::session().await?;
        let unique = connection
            .unique_name()
            .map(|n| n.to_string())
            .ok_or_else(|| zbus::Error::Failure("no unique name".into()))?;
        let token = format!(
            "nautaz_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let path = model::request_path(&unique, &token);
        let expected = proxy(&connection, &path, REQUEST).await?;
        let mut responses = expected.receive_signal("Response").await?;
        let filters = model::portal_filters(request.pick, &request.wanted, &request.all);
        let mut options: HashMap<&str, Variant> = HashMap::new();
        options.insert("handle_token", Variant::from(token.as_str()));
        options.insert("accept_label", Variant::from(request.accept.as_str()));
        options.insert("modal", Variant::from(true));
        options.insert("multiple", Variant::from(false));
        if request.pick == model::Pick::Folder {
            // FileChooser v3+: a folder instead of a file (older portals ignore it).
            options.insert("directory", Variant::from(true));
        } else {
            options.insert("current_filter", Variant::from(filters[0].clone()));
            options.insert("filters", Variant::from(filters));
        }
        if let Some(start) = &request.start {
            options.insert("current_folder", Variant::from(model::portal_folder(start)));
        }
        let parent = model::parent_window(request.parent_xid);
        let chooser = proxy(&connection, PATH, CHOOSER).await?;
        let cancel = Arc::new(Cancel::default());
        *closer.lock().unwrap() =
            CloseHandle::Portal(connection.clone(), path.clone(), cancel.clone());
        let handle: OwnedObjectPath = chooser
            .call(
                "OpenFile",
                &(parent.as_str(), request.title.as_str(), options),
            )
            .await?;
        // Old portals ignore `handle_token`: listen on the path they return instead.
        let message = if handle.as_str() == path {
            next(&mut responses, &cancel).await
        } else {
            *closer.lock().unwrap() = CloseHandle::Portal(
                connection.clone(),
                handle.as_str().to_owned(),
                cancel.clone(),
            );
            let other = proxy(&connection, handle.as_str(), REQUEST).await?;
            let mut stream = other.receive_signal("Response").await?;
            next(&mut stream, &cancel).await
        };
        let Some(message) = message else {
            // Closed from the window: the field is left as it was.
            return Ok(Outcome::Cancelled);
        };
        let (response, mut results): (u32, HashMap<String, OwnedVariant>) =
            message.body().deserialize()?;
        let uris: Vec<String> = results
            .remove("uris")
            .and_then(|v| Vec::<String>::try_from(v).ok())
            .unwrap_or_default();
        Ok(model::portal_outcome(response, &uris))
    }
}
