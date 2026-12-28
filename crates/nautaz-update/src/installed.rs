//! Spec 059 (A07, A08): what kind of copy this Nautaz is, and so how it is updated. Pure:
//! the caller brings the facts.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// Without an engine inside.
    Light,
    Full,
}

impl Variant {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Full => "full",
        }
    }
}

/// Folder of the Debian package.
pub const DEB_DIR: &str = "/opt/nautaz";
pub const DEB_COMMAND: &str = "/usr/bin/nautaz";
pub const DEB_LIST: &str = "/var/lib/dpkg/info/nautaz.list";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Copy {
    AppImage {
        path: PathBuf,
    },
    /// Light since the version after 0.11.0; the ones before had Chromium inside.
    Deb {
        variant: Variant,
    },
    /// `<root>/versions/<v>` with `<root>/current` (`nautaz update setup` or `apply`).
    Managed {
        root: PathBuf,
        variant: Variant,
    },
    /// A package somebody unpacked and runs where it is.
    Unpacked {
        dir: PathBuf,
        variant: Variant,
    },
    /// Built from source.
    Development,
    Unknown,
}

impl Copy {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::AppImage { .. } => "appimage",
            Self::Deb { .. } => "deb",
            Self::Managed { .. } => "managed",
            Self::Unpacked { .. } => "unpacked",
            Self::Development => "development",
            Self::Unknown => "unknown",
        }
    }

    pub fn variant(&self) -> Variant {
        match self {
            Self::Deb { variant }
            | Self::Managed { variant, .. }
            | Self::Unpacked { variant, .. } => *variant,
            _ => Variant::Full,
        }
    }

    /// The file of the release this copy is updated with. There is one Debian package: the
    /// light one, also for who has an older one with Chromium inside.
    pub fn file_id(&self) -> Option<&'static str> {
        match self {
            Self::AppImage { .. } => Some("linux-appimage-x86_64"),
            Self::Deb { .. } => Some("linux-deb-x86_64"),
            Self::Managed { variant, .. } => Some(match variant {
                Variant::Light => "linux-base-x86_64",
                Variant::Full => "linux-tar-x86_64",
            }),
            _ => None,
        }
    }

    /// What the user runs, also after the update.
    pub fn command(&self) -> Option<PathBuf> {
        match self {
            Self::AppImage { path } => Some(path.clone()),
            Self::Deb { .. } => Some(DEB_COMMAND.into()),
            Self::Managed { root, .. } => Some(root.join("current/bin/nautaz")),
            _ => None,
        }
    }
}

pub struct Facts<'a> {
    pub os: &'a str,
    pub arch: &'a str,
    /// Canonical path of the `nautaz` the user runs (the base, not its engine).
    pub executable: Option<&'a Path>,
    /// `$APPIMAGE` and `$APPDIR`: programs started from an AppImage inherit them.
    pub appimage: Option<&'a Path>,
    pub appdir: Option<&'a Path>,
    pub is_file: &'a dyn Fn(&Path) -> bool,
    pub read_link: &'a dyn Fn(&Path) -> Option<PathBuf>,
}

pub fn detect(facts: &Facts<'_>) -> Copy {
    let Some(exe) = facts.executable else {
        return Copy::Unknown;
    };
    if crate::settings::is_development(exe) {
        return Copy::Development;
    }
    if (facts.os, facts.arch) != ("linux", "x86_64") {
        return Copy::Unknown;
    }
    if let (Some(path), Some(dir)) = (facts.appimage, facts.appdir)
        && path.is_absolute()
        && dir.parent().is_some()
        && exe.starts_with(dir)
        && (facts.is_file)(path)
    {
        return Copy::AppImage { path: path.into() };
    }
    let Some((dir, variant)) = bundle(exe) else {
        return Copy::Unknown;
    };
    if !(facts.is_file)(&dir.join("VERSION")) {
        return Copy::Unknown;
    }
    if dir == Path::new(DEB_DIR) && (facts.is_file)(Path::new(DEB_LIST)) {
        return Copy::Deb { variant };
    }
    if let Some(versions) = dir.parent()
        && versions.file_name().is_some_and(|name| name == "versions")
        && let Some(root) = versions.parent()
        && (facts.read_link)(&root.join("current"))
            .is_some_and(|target| target.starts_with("versions"))
    {
        return Copy::Managed {
            root: root.into(),
            variant,
        };
    }
    Copy::Unpacked {
        dir: dir.into(),
        variant,
    }
}

/// `<dir>/bin/nautaz` is the light package; the launcher of the full one runs
/// `<dir>/lib/nautaz/nautaz`.
fn bundle(exe: &Path) -> Option<(&Path, Variant)> {
    let folder = exe.parent()?;
    if folder.file_name()? == "bin" {
        return Some((folder.parent()?, Variant::Light));
    }
    if folder.ends_with("lib/nautaz") {
        return Some((folder.parent()?.parent()?, Variant::Full));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    struct World<'a> {
        exe: &'a str,
        appimage: Option<&'a str>,
        appdir: Option<&'a str>,
        files: &'a [&'a str],
        current: Option<&'a str>,
        os: &'a str,
    }

    const WORLD: World<'static> = World {
        exe: "",
        appimage: None,
        appdir: None,
        files: &[],
        current: None,
        os: "linux",
    };

    fn at(world: World<'_>) -> Copy {
        detect(&Facts {
            os: world.os,
            arch: "x86_64",
            executable: Some(Path::new(world.exe)),
            appimage: world.appimage.map(Path::new),
            appdir: world.appdir.map(Path::new),
            is_file: &|path| world.files.iter().any(|file| Path::new(file) == path),
            read_link: &|path| {
                path.ends_with("current")
                    .then(|| world.current.map(PathBuf::from))?
            },
        })
    }

    // Linux paths, which are not absolute on Windows.
    #[cfg(unix)]
    #[test]
    fn a07_an_appimage_is_the_one_this_process_runs_from() {
        let world = |exe| World {
            exe,
            appimage: Some("/home/me/Nautaz.AppImage"),
            appdir: Some("/tmp/.mount_NautX"),
            files: &["/home/me/Nautaz.AppImage", "/opt/n/VERSION"],
            ..WORLD
        };
        let copy = at(world("/tmp/.mount_NautX/lib/nautaz/nautaz"));
        assert_eq!(copy.kind(), "appimage");
        assert_eq!(copy.file_id(), Some("linux-appimage-x86_64"));
        // Another Nautaz started from a terminal that an AppImage opened.
        assert_eq!(at(world("/opt/n/lib/nautaz/nautaz")).kind(), "unpacked");
    }

    #[test]
    fn a07_e16_the_deb_needs_the_package_database_and_says_its_variant() {
        let files = &["/opt/nautaz/VERSION", DEB_LIST];
        let light = "/opt/nautaz/bin/nautaz";
        for (exe, variant) in [
            (light, Variant::Light),
            ("/opt/nautaz/lib/nautaz/nautaz", Variant::Full),
        ] {
            let copy = at(World {
                exe,
                files,
                ..WORLD
            });
            assert_eq!((copy.kind(), copy.variant()), ("deb", variant));
            assert_eq!(copy.file_id(), Some("linux-deb-x86_64"));
        }
        let exe = light;
        let files = &["/opt/nautaz/VERSION"];
        assert_eq!(
            at(World {
                exe,
                files,
                ..WORLD
            })
            .kind(),
            "unpacked"
        );
    }

    #[test]
    fn a08_a_managed_folder_keeps_its_variant() {
        let light = World {
            exe: "/h/n/versions/0.11.0/bin/nautaz",
            files: &["/h/n/versions/0.11.0/VERSION"],
            current: Some("versions/0.12.0"),
            ..WORLD
        };
        let copy = at(light);
        assert_eq!(
            copy,
            Copy::Managed {
                root: "/h/n".into(),
                variant: Variant::Light
            }
        );
        assert_eq!(copy.file_id(), Some("linux-base-x86_64"));
        assert_eq!(copy.command(), Some("/h/n/current/bin/nautaz".into()));
        let full = World {
            exe: "/h/n/versions/0.11.0/lib/nautaz/nautaz",
            files: &["/h/n/versions/0.11.0/VERSION"],
            current: Some("versions/0.11.0"),
            ..WORLD
        };
        assert_eq!(at(full).file_id(), Some("linux-tar-x86_64"));
        // The folder looks like one but nothing manages it.
        let unmanaged = World {
            exe: "/h/n/versions/0.11.0/bin/nautaz",
            files: &["/h/n/versions/0.11.0/VERSION"],
            ..WORLD
        };
        assert_eq!(at(unmanaged).kind(), "unpacked");
    }

    #[test]
    fn a07_anything_else_is_not_touched() {
        let exe = |exe| at(World { exe, ..WORLD });
        assert_eq!(exe("/src/target/debug/nautaz"), Copy::Development);
        assert_eq!(exe("/home/me/nautaz"), Copy::Unknown);
        assert_eq!(exe("/usr/local/bin/nautaz"), Copy::Unknown);
        let mac = World {
            exe: "/Applications/Nautaz.app/Contents/MacOS/nautaz",
            os: "macos",
            ..WORLD
        };
        assert_eq!(at(mac).file_id(), None);
    }
}
