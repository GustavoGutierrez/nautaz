//! Spec 059 (A07, A09): the Debian package, which only root can replace.
//!
//! `nautaz update install` and the window run as the user and only ask for permission at the
//! end, for `/usr/bin/nautaz update install-deb` (with `sudo` or `pkexec`): they send the
//! signed release and the package through a pipe. Root takes no path, option or variable from
//! them; it writes its own copy where only root can and verifies signature, version, size and
//! hash there.
//!
//! The engines of the light package (spec 055, E16) belong to each user, and root never
//! touches a user's folder. So the order is the one of [`super::install`]: the new base is
//! unpacked in the user's downloads and there it is tested and installs and tests its
//! engines, all without permission. A failure or a cut until then changes nothing in use: the
//! current base always finds the engines of its own version. The last step is the package.
//! (Chromium's sandbox works from there too: the AppArmor profile of `/opt/nautaz` goes with
//! every program that this one starts.)
//!
//! `sudo nautaz update install` still works, and replaces only the package: each user with
//! engines gets `ENGINE_VERSION_MISMATCH` with the command that brings the new ones.

use super::files::{self, Downloads};
use super::{Found, Installation, Plan, Progress, Step, cut};
use nautaz_update::artifact::verify_artifact;
use nautaz_update::installed::{Copy, DEB_COMMAND};
use nautaz_update::release::{self, MAX_RELEASE_BYTES, Offer, RemoteFile};
use nautaz_update::{Result, UpdateError};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

/// Of root only.
pub const STATE_DIR: &str = "/var/lib/nautaz-updates";
pub const PKEXEC: &str = "/usr/bin/pkexec";
const SUDO: &str = "/usr/bin/sudo";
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
    if !super::is_root() || !matches!(this.copy, Copy::Deb { .. }) {
        return Err(UpdateError::new(
            "UPDATE_NEEDS_ROOT",
            "this is a step of `nautaz update install` with the Debian package; use that command",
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

/// Whether this system has a way to ask for permission.
pub fn can_ask() -> bool {
    [SUDO, PKEXEC]
        .iter()
        .any(|program| Path::new(program).is_file())
}

/// The program that asks for permission now, before anything is downloaded.
pub fn asker(window: bool) -> Result<&'static str> {
    let there = |program: &str| Path::new(program).is_file();
    // Both ask at the terminal of the process, not at its stdin.
    let terminal = || std::fs::File::open("/dev/tty").is_ok();
    let without_password = || {
        Command::new(SUDO)
            .args(["-n", "true"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    };
    if window && there(PKEXEC) {
        return Ok(PKEXEC);
    }
    if there(SUDO) && (terminal() || without_password()) {
        return Ok(SUDO);
    }
    if there(PKEXEC) && terminal() {
        return Ok(PKEXEC);
    }
    Err(UpdateError::new(
        "UPDATE_NEEDS_ROOT",
        "the Debian package belongs to the system and there is no terminal to ask for permission; run this in one: nautaz update install",
    ))
}

impl Installation {
    /// As the user, with everything downloaded. `privileged` gets the signed release and the
    /// package.
    pub(super) fn replace_package(
        &self,
        found: &Found,
        plan: &Plan,
        downloads: &Downloads,
        progress: Progress<'_>,
        privileged: &dyn Fn(&[u8], &Path) -> Result<()>,
    ) -> Result<()> {
        self.align_engines()?;
        progress(Step::Testing, 0, 0);
        let package = downloads.path(&plan.file);
        let unpacked = downloads.unpack(&package)?;
        cut("testing");
        self.test_new(&unpacked.join("opt/nautaz"), plan, downloads)?;
        progress(Step::Installing, 0, 0);
        cut("installing");
        let done = privileged(&found.envelope, &package);
        if done.is_err()
            && let Err(error) = self.align_engines()
        {
            tracing::warn!(%error, "the engines of this version are not the active ones");
        }
        done
    }
}

/// The user's side: asks for permission with `asker` and sends everything.
pub fn send(asker: &Path, envelope: &[u8], package: &Path) -> Result<()> {
    let mut package = std::fs::File::open(package).map_err(failed)?;
    let mut command = Command::new(asker);
    command
        .args([DEB_COMMAND, "update", PRIVILEGED])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = nautaz_runtime::file_lock::spawn_written(&mut command)
        .map_err(|error| failed(format!("{}: {error}", asker.display())))?;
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
    // pkexec: 126 is the dialog closed, 127 is not authorized. sudo: 1, as Nautaz, which
    // always answers something.
    let code = output.status.code();
    if matches!(code, Some(126 | 127)) || code == Some(1) && output.stdout.is_empty() {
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
