//! `nautaz update setup`: turns the package a person unpacked into an installation of that
//! user that updates itself. It is the only step between the `.tar.gz` and `nautaz`.

use super::{Installation, env};
use nautaz_update::install as managed;
use nautaz_update::installed::Copy;
use nautaz_update::{Result, UpdateError};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

pub fn arguments(args: &[&str]) -> Option<(Option<PathBuf>, bool)> {
    let (mut root, mut yes) = (None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--yes" => yes = true,
            "--root" => root = Some(PathBuf::from(args.next()?)),
            _ => return None,
        }
    }
    Some((root, yes))
}

fn failed(what: &str, path: &Path, error: std::io::Error) -> UpdateError {
    UpdateError::new("UPDATE_IO", format!("{what} {}: {error}", path.display()))
}

pub fn run(root: Option<PathBuf>, yes: bool) -> Result<Value> {
    let this = Installation::current();
    let dir = match &this.copy {
        Copy::Unpacked { dir, .. } => dir.clone(),
        Copy::Managed { root, .. } => {
            return Err(UpdateError::new(
                "SETUP_EXISTS",
                format!(
                    "this Nautaz is already installed in {}; update it with `nautaz update install`",
                    root.display()
                ),
            ));
        }
        _ => {
            return Err(UpdateError::new(
                "SETUP_NOT_A_PACKAGE",
                "run it from the unpacked .tar.gz: <folder>/bin/nautaz update setup",
            ));
        }
    };
    if super::is_root() {
        return Err(UpdateError::new(
            "UPDATE_AS_ITS_USER",
            "Nautaz is installed for one user and its browser does not run as root; repeat as the user who will run it, without sudo",
        ));
    }
    let home = env("HOME").filter(|home| home.starts_with('/'));
    let data = env("XDG_DATA_HOME")
        .filter(|dir| dir.starts_with('/'))
        .map(PathBuf::from)
        .or_else(|| {
            home.as_ref()
                .map(|home| Path::new(home).join(".local/share"))
        });
    let root = match (root, &data) {
        (Some(root), _) => std::path::absolute(&root).map_err(|e| failed("read", &root, e))?,
        (None, Some(data)) => data.join("nautaz/app"),
        (None, None) => return Err(UpdateError::new("UPDATE_IO", "set HOME or use --root")),
    };
    super::cli::confirm(
        yes,
        &format!("Install Nautaz {} in {}?", this.version, root.display()),
    )?;
    let version = managed::setup(&root, &dir)?;
    let nautaz = root.join("current/bin/nautaz");
    let link = home.map(|home| Path::new(&home).join(".local/bin/nautaz"));
    let linked = match &link {
        Some(link) => put_link(link, &nautaz)?,
        None => false,
    };
    let menu = match &data {
        Some(data) => put_menu_entry(data, &root)?,
        None => false,
    };
    Ok(json!({
        "outcome": "installed",
        "version": version.to_string(),
        "root": root,
        "command": if linked { link.as_deref() } else { Some(nautaz.as_path()) },
        "menuEntry": menu,
        "next": (this.copy.variant() == nautaz_update::installed::Variant::Light)
            .then_some("nautaz engines install chromium"),
    }))
}

/// `false` if something else has that name: it is left alone.
fn put_link(link: &Path, target: &Path) -> Result<bool> {
    if let Ok(found) = fs::symlink_metadata(link) {
        let ours = found.is_symlink() && fs::read_link(link).is_ok_and(|to| to == target);
        return Ok(ours);
    }
    let dir = link.parent().unwrap_or(link);
    fs::create_dir_all(dir).map_err(|e| failed("create", dir, e))?;
    std::os::unix::fs::symlink(target, link).map_err(|e| failed("link", link, e))?;
    Ok(true)
}

fn put_menu_entry(data: &Path, root: &Path) -> Result<bool> {
    let path = data.join("applications/nautaz.desktop");
    let from = root.join("current/share/applications/nautaz.desktop");
    if path.exists() || !from.is_file() {
        return Ok(false);
    }
    let text = fs::read_to_string(&from).map_err(|e| failed("read", &from, e))?;
    let current = root.join("current");
    // Quoted as the desktop entry format asks.
    let quoted = |path: PathBuf| {
        let mut text = String::from("\"");
        for c in path.to_string_lossy().chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                text.push('\\');
            }
            text.push(c);
        }
        text + "\""
    };
    let lines = text.lines().map(|line| {
        if let Some(rest) = line.strip_prefix("Exec=nautaz") {
            format!("Exec={}{rest}", quoted(current.join("bin/nautaz")))
        } else if line.starts_with("TryExec=") {
            format!("TryExec={}", current.join("bin/nautaz").display())
        } else if line.starts_with("Icon=") {
            let icon = current.join("share/icons/hicolor/scalable/apps/nautaz.svg");
            format!("Icon={}", icon.display())
        } else {
            line.to_owned()
        }
    });
    let text: String = lines.map(|line| line + "\n").collect();
    let dir = path.parent().unwrap_or(data);
    fs::create_dir_all(dir).map_err(|e| failed("create", dir, e))?;
    fs::write(&path, text).map_err(|e| failed("write", &path, e))?;
    Ok(true)
}
