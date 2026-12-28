//! Spec 059 (A07, A09): the Debian package, which only root can replace.
//!
//! In a terminal the whole command runs under `sudo`. The window keeps running as the user
//! and starts `pkexec /usr/bin/nautaz update install-deb`: it sends the signed release and
//! the package through a pipe. Root takes no path, option or variable from it; it writes its
//! own copy where only root can and verifies signature, version, size and hash there.

use super::files::{self, Downloads};
use super::{Found, Installation, Progress, Step};
use nautaz_update::artifact::verify_artifact;
use nautaz_update::fetch::Fetch;
use nautaz_update::installed::{Copy, DEB_COMMAND};
use nautaz_update::release::{self, MAX_RELEASE_BYTES, Offer, RemoteFile};
use nautaz_update::{Result, UpdateError};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

/// Of root only.
pub const STATE_DIR: &str = "/var/lib/nautaz-updates";
pub const PKEXEC: &str = "/usr/bin/pkexec";
pub const PRIVILEGED: &str = "install-deb";

fn failed(why: impl std::fmt::Display) -> UpdateError {
    UpdateError::new("UPDATE_PACKAGE_FAILED", why.to_string())
}

/// Installs a verified package that only root can write.
pub fn install(package: &Path, file: &RemoteFile) -> Result<()> {
    verify_artifact(package, &file.artifact())?;
    // apt checks the dependencies before it touches anything; dpkg alone would not.
    let status = Command::new("/usr/bin/apt-get")
        .args([
            "install",
            "--yes",
            "--no-remove",
            "-o",
            "DPkg::Lock::Timeout=60",
        ])
        .arg(package)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        // stdout is for the answer.
        .stdout(std::io::stderr())
        .status()
        .map_err(failed)?;
    if status.success() {
        return Ok(());
    }
    Err(failed(format!("apt-get: {status}")))
}

/// The privileged side: root reads the release and the package from `input`.
pub fn receive(this: &Installation, input: &mut dyn BufRead) -> Result<Value> {
    if !super::is_root() || this.copy != Copy::Deb {
        return Err(UpdateError::new(
            "UPDATE_NEEDS_ROOT",
            "this command is for the window of the Debian package; use `sudo nautaz update install`",
        ));
    }
    let (release, file) = read_release(this, input)?;
    let downloads = Downloads::open(this.cache.as_deref(), &release)?;
    let path = downloads.path(&file);
    let _ = std::fs::remove_file(&path);
    files::room(&[(Path::new("/opt"), file.on_disk())], &|path| {
        nautaz_engines::cli::free_bytes(path)
    })?;
    let mut copy = std::fs::File::create_new(&path).map_err(failed)?;
    std::io::copy(&mut input.take(file.size), &mut copy).map_err(failed)?;
    copy.sync_all().map_err(failed)?;
    drop(copy);
    let result = install(&path, &file);
    downloads.discard();
    result?;
    Ok(json!({"outcome": "installed", "version": release, "previous": this.version.to_string()}))
}

/// `<length>\n<latest.json>`: only a release of a trusted key, newer than this one.
pub(super) fn read_release(
    this: &Installation,
    input: &mut dyn BufRead,
) -> Result<(String, RemoteFile)> {
    let mut length = String::new();
    input.take(20).read_line(&mut length).map_err(failed)?;
    let length: u64 = length
        .trim()
        .parse()
        .ok()
        .filter(|length| *length <= MAX_RELEASE_BYTES)
        .ok_or_else(|| failed("no release was sent"))?;
    let mut envelope = Vec::new();
    input
        .take(length)
        .read_to_end(&mut envelope)
        .map_err(failed)?;
    let release = release::verify(&envelope, &this.keys)?.release;
    match release::offer(&release, &this.version, None)? {
        Offer::Available | Offer::Skipped => {}
        Offer::TooOld => return Err(super::too_old(&release).error()),
        Offer::UpToDate => {
            return Err(UpdateError::new(
                "UPDATE_DOWNGRADE",
                format!("{} is not newer than {}", release.version, this.version),
            ));
        }
    }
    let file = this.plan(&release)?.file;
    Ok((release.version, file))
}

impl Installation {
    /// From the window: downloads as the user, and root installs its own copy.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn install_with_permission(
        &self,
        fetch: &dyn Fetch,
        found: &Found,
        cancel: &AtomicBool,
        progress: Progress<'_>,
    ) -> Result<Value> {
        let release = &found.release.release;
        let plan = self.plan(release)?;
        let downloads = Downloads::open(self.cache.as_deref(), &release.version)?;
        self.download(fetch, &plan, &downloads, cancel, progress)?;
        progress(Step::Installing, 0, 0);
        // On failure the download stays for the next attempt.
        send(
            Path::new(PKEXEC),
            &found.envelope,
            &downloads.path(&plan.file),
        )?;
        downloads.discard();
        Ok(json!({"outcome": "installed", "version": release.version}))
    }
}

/// The user's side: asks for permission with `pkexec` and sends everything.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub fn send(pkexec: &Path, envelope: &[u8], package: &Path) -> Result<()> {
    let mut package = std::fs::File::open(package).map_err(failed)?;
    let mut command = Command::new(pkexec);
    command
        .args([DEB_COMMAND, "update", PRIVILEGED])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = nautaz_runtime::file_lock::spawn_written(&mut command)
        .map_err(|error| failed(format!("{}: {error}", pkexec.display())))?;
    let mut input = child.stdin.take().expect("piped");
    // It ends early if permission is not given: the exit code says why.
    let _ = writeln!(input, "{}", envelope.len())
        .and_then(|()| input.write_all(envelope))
        .and_then(|()| std::io::copy(&mut package, &mut input).map(drop));
    drop(input);
    let output = child.wait_with_output().map_err(failed)?;
    if output.status.success() {
        return Ok(());
    }
    // pkexec: 126 is the dialog closed, 127 is not authorized.
    if matches!(output.status.code(), Some(126 | 127)) {
        return Err(UpdateError::new(
            "CANCELLED",
            "permission to install was not given",
        ));
    }
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    Err(failed(
        answer["error"]["message"]
            .as_str()
            .map_or_else(|| output.status.to_string(), str::to_owned),
    ))
}
