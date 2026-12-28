//! Spec 059 (A03, A09): the network side of updates, behind [`nautaz_update::fetch::Fetch`].
//!
//! HTTPS only, and only the origins of [`origin`], checked again at every redirect. The
//! requests say nothing about the user: no identifiers, no installed version, no cookies.

pub mod origin;

use nautaz_update::fetch::Fetch;
use nautaz_update::release::{MAX_RELEASE_BYTES, RELEASE_URL, RemoteFile};
use nautaz_update::{Result, UpdateError};
use origin::{Origins, Purpose};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

const MAX_REDIRECTS: usize = 3;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
/// Without a single byte for this long, the download has failed.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
const CHUNK: usize = 256 * 1024;

/// Debug builds only: a local server with its own certificate authority.
#[cfg(debug_assertions)]
pub const ENV_TEST_URL: &str = "NAUTAZ_TEST_RELEASE_URL";
#[cfg(debug_assertions)]
pub const ENV_TEST_CA: &str = "NAUTAZ_TEST_RELEASE_CA";

pub struct Https {
    release_url: String,
    origins: Origins,
    agent: ureq::Agent,
}

impl Https {
    /// The published release of nautaz.dev.
    pub fn new() -> Result<Self> {
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var(ENV_TEST_URL) {
            let origins = Origins::only(&url)?;
            return Ok(Self {
                agent: agent(test_roots()?),
                release_url: url,
                origins,
            });
        }
        Ok(Self {
            release_url: RELEASE_URL.into(),
            origins: Origins::published(),
            agent: agent(ureq::tls::RootCerts::WebPki),
        })
    }

    /// Follows redirects by hand: each hop has to be an expected origin.
    fn get(&self, url: &str, purpose: Purpose) -> Result<ureq::Body> {
        let mut url = url.to_owned();
        for _ in 0..=MAX_REDIRECTS {
            self.origins.check(&url, purpose)?;
            let response = self
                .agent
                .get(&url)
                .call()
                .map_err(|error| failed(&url, error))?;
            let status = response.status().as_u16();
            match status {
                200 => return Ok(response.into_body()),
                301 | 302 | 303 | 307 | 308 => {
                    let location = response
                        .headers()
                        .get("location")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default();
                    url = origin::join(&url, location)?;
                }
                404 => {
                    return Err(UpdateError::new(
                        "UPDATE_NOT_PUBLISHED",
                        format!("{} is not published", origin::shown(&url)),
                    ));
                }
                _ => {
                    return Err(UpdateError::new(
                        "UPDATE_SERVER",
                        format!("{} answered {status}", origin::shown(&url)),
                    ));
                }
            }
        }
        Err(UpdateError::new("UPDATE_SERVER", "too many redirects"))
    }
}

fn agent(roots: ureq::tls::RootCerts) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("nautaz")
        // A connection kept from one file to the next fails if the server closes it meanwhile.
        .max_idle_connections(0)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_TIMEOUT))
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(roots).build())
        .build()
        .into()
}

#[cfg(debug_assertions)]
fn test_roots() -> Result<ureq::tls::RootCerts> {
    let invalid = |why: String| UpdateError::new("UPDATE_TEST_CA", why);
    let path = std::env::var(ENV_TEST_CA).map_err(|error| invalid(error.to_string()))?;
    let pem = std::fs::read(path).map_err(|error| invalid(error.to_string()))?;
    let ca = ureq::tls::Certificate::from_pem(&pem).map_err(|error| invalid(error.to_string()))?;
    Ok(ureq::tls::RootCerts::new_with_certs(&[ca]))
}

fn failed(url: &str, error: impl std::fmt::Display) -> UpdateError {
    UpdateError::new("UPDATE_OFFLINE", format!("{}: {error}", origin::shown(url)))
}

/// Reads in a thread of its own, so cancelling never waits for the server.
fn chunks(body: ureq::Body) -> std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (send, receive) = sync_channel(4);
    std::thread::spawn(move || {
        let mut reader = body.into_reader();
        loop {
            let mut chunk = vec![0; CHUNK];
            let read = reader.read(&mut chunk);
            let last = !matches!(read, Ok(1..));
            let sent = send.send(read.map(|read| {
                chunk.truncate(read);
                chunk
            }));
            if last || sent.is_err() {
                return;
            }
        }
    });
    receive
}

impl Fetch for Https {
    fn release(&self) -> Result<Vec<u8>> {
        let body = self.get(&self.release_url, Purpose::Release)?;
        let mut bytes = Vec::new();
        copy(
            body,
            &self.release_url,
            MAX_RELEASE_BYTES,
            &AtomicBool::new(false),
            &mut |chunk| {
                bytes.extend_from_slice(chunk);
                Ok(())
            },
        )?;
        Ok(bytes)
    }

    fn file(
        &self,
        file: &RemoteFile,
        to: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &AtomicBool,
    ) -> Result<()> {
        let io = |error: std::io::Error| {
            let code = match error.kind() {
                std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => {
                    "UPDATE_DISK_FULL"
                }
                _ => "UPDATE_IO",
            };
            UpdateError::new(code, format!("write {}: {error}", to.display()))
        };
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        let body = self.get(&file.url, Purpose::File)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = options.open(to).map_err(io)?;
        let mut done = 0;
        copy(body, &file.url, file.size, cancel, &mut |chunk| {
            out.write_all(chunk).map_err(io)?;
            done += chunk.len() as u64;
            progress(done);
            Ok(())
        })?;
        if done != file.size {
            return Err(UpdateError::new(
                "ARTIFACT_SIZE_MISMATCH",
                format!(
                    "{} has {done} bytes, the release says {}",
                    file.name, file.size
                ),
            ));
        }
        out.sync_all().map_err(io)
    }
}

fn cancelled() -> UpdateError {
    UpdateError::new("CANCELLED", "the download was cancelled")
}

fn copy(
    body: ureq::Body,
    url: &str,
    limit: u64,
    cancel: &AtomicBool,
    write: &mut dyn FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let chunks = chunks(body);
    let mut total = 0u64;
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        match chunks.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(chunk)) if chunk.is_empty() => return Ok(()),
            Ok(Ok(chunk)) => {
                total += chunk.len() as u64;
                if total > limit {
                    return Err(UpdateError::new(
                        "ARTIFACT_SIZE_MISMATCH",
                        format!("{} has more than {limit} bytes", origin::shown(url)),
                    ));
                }
                write(&chunk)?;
                last = Instant::now();
            }
            Ok(Err(error)) => return Err(failed(url, error)),
            Err(RecvTimeoutError::Timeout) if last.elapsed() < STALL_TIMEOUT => {}
            Err(_) => return Err(failed(url, "the server stopped sending")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run it after changing `packaging/engines/firefox.json`, by hand:
    /// `cargo test --locked -p nautaz-download -- --ignored`, and compare the SHA-256.
    #[test]
    #[ignore = "downloads Firefox (93 MB) from Mozilla"]
    fn m16_the_pinned_firefox_comes_from_mozillas_server() {
        let pin = include_str!("../../../packaging/engines/firefox.json");
        let text = |key: &str| {
            let after = pin.split(&format!("\"{key}\": ")).nth(1).unwrap();
            let end = after.find([',', '\n']).unwrap();
            after[..end].trim_matches('"').to_owned()
        };
        let file = RemoteFile {
            name: "firefox.tar.xz".into(),
            url: text("url"),
            size: text("size").parse().unwrap(),
            sha256: text("sha256"),
            installed_size: None,
        };
        let to = std::env::temp_dir().join(format!("nautaz-firefox-{}.tar.xz", std::process::id()));
        let https = Https {
            release_url: RELEASE_URL.into(),
            origins: Origins::published(),
            agent: agent(ureq::tls::RootCerts::WebPki),
        };
        let done = https.file(&file, &to, &mut |_| (), &AtomicBool::new(false));
        let size = std::fs::metadata(&to).map(|found| found.len());
        eprintln!("{}: expected SHA-256 {}", to.display(), file.sha256);
        done.unwrap();
        assert_eq!(size.unwrap(), file.size);
    }
}
