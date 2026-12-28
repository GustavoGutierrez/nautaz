//! Spec 042 C01: the canonical executable an agent should launch, and the `nautaz` entry.
//!
//! Order: `$APPIMAGE`; the package launcher (`NAUTAZ_LAUNCHER_LIB`, set by `bin/nautaz`):
//! `/usr/bin/nautaz` when it resolves to that same launcher, else `<bundle>/bin/nautaz`;
//! otherwise this process's canonical executable. A development build (with `libcef.so`
//! next to the binary and no launcher) also gets `LD_LIBRARY_PATH`. A path found inside a
//! project is never used as the executable.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Package symlink to the launcher (`.deb`).
pub const USR_BIN: &str = "/usr/bin/nautaz";
/// Set by the package launcher to its `lib/nautaz` directory.
pub const ENV_LAUNCHER_LIB: &str = "NAUTAZ_LAUNCHER_LIB";
/// Set by the AppImage runtime to the image path.
pub const ENV_APPIMAGE: &str = "APPIMAGE";
const CEF_LIBRARY: &str = "libcef.so";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExeVia {
    AppImage,
    UsrBin,
    Launcher,
    CurrentExe,
}

impl ExeVia {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AppImage => "appimage",
            Self::UsrBin => "usr-bin",
            Self::Launcher => "launcher",
            Self::CurrentExe => "current-exe",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedExe {
    pub command: PathBuf,
    pub via: ExeVia,
    /// Extra environment for the entry (only `LD_LIBRARY_PATH` of a development build).
    pub env: BTreeMap<String, String>,
}

/// Process and filesystem facts, injected so the decision is testable.
pub struct ExeFacts<'a> {
    pub appimage: Option<&'a Path>,
    pub launcher_lib: Option<&'a Path>,
    /// Canonical `current_exe()`.
    pub current_exe: Option<&'a Path>,
    pub canonicalize: &'a dyn Fn(&Path) -> Option<PathBuf>,
    pub is_file: &'a dyn Fn(&Path) -> bool,
}

pub fn resolve_executable(facts: &ExeFacts<'_>) -> Option<ResolvedExe> {
    let plain = |command: PathBuf, via| ResolvedExe {
        command,
        via,
        env: BTreeMap::new(),
    };
    if let Some(appimage) = facts.appimage {
        return Some(plain(appimage.to_path_buf(), ExeVia::AppImage));
    }
    // The launcher runs `<lib>/nautaz`. A terminal opened from the full package exports the
    // variable too, and then it says nothing about another `nautaz` started there.
    let ours = |lib: &Path| {
        let lib = (facts.canonicalize)(lib).unwrap_or_else(|| lib.to_path_buf());
        facts.current_exe.and_then(Path::parent) == Some(&lib)
    };
    if let Some(lib) = facts.launcher_lib.filter(|lib| ours(lib))
        && let Some(bundle) = lib.parent().and_then(Path::parent)
    {
        let launcher = bundle.join("bin").join("nautaz");
        let usr_bin = (facts.canonicalize)(Path::new(USR_BIN));
        let ours = (facts.canonicalize)(&launcher).unwrap_or_else(|| launcher.clone());
        if usr_bin.is_some_and(|target| target == ours) {
            return Some(plain(PathBuf::from(USR_BIN), ExeVia::UsrBin));
        }
        return Some(plain(launcher, ExeVia::Launcher));
    }
    let current = facts.current_exe?.to_path_buf();
    let mut resolved = plain(current.clone(), ExeVia::CurrentExe);
    if let Some(dir) = current.parent()
        && (facts.is_file)(&dir.join(CEF_LIBRARY))
    {
        resolved
            .env
            .insert("LD_LIBRARY_PATH".into(), dir.display().to_string());
    }
    Some(resolved)
}

/// The `nautaz` entry: `{"command", "args": ["mcp"(, "--socket", S)], "env"?}`; `--socket`
/// only when `socket` is given (it differs from the default endpoint). `stdio_type` adds
/// `"type": "stdio"` (Claude Code files).
pub fn desired_entry(exe: &ResolvedExe, socket: Option<&Path>, stdio_type: bool) -> Value {
    let mut args = vec![json!("mcp")];
    if let Some(socket) = socket {
        args.push(json!("--socket"));
        args.push(json!(socket.display().to_string()));
    }
    let mut entry = Map::new();
    if stdio_type {
        entry.insert("type".into(), json!("stdio"));
    }
    entry.insert("command".into(), json!(exe.command.display().to_string()));
    entry.insert("args".into(), Value::Array(args));
    if !exe.env.is_empty() {
        entry.insert("env".into(), json!(exe.env));
    }
    Value::Object(entry)
}

/// `Some(socket)` when it is not the default endpoint (then the entry must name it).
pub fn socket_arg<'a>(socket: &'a Path, default: Option<&Path>) -> Option<&'a Path> {
    (default != Some(socket)).then_some(socket)
}

/// Spec 055 (E02): the `nautaz` the user runs, when this process is the engine it handed
/// over to. Agents get that one: the engine's folder changes with every update.
static BASE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Set once, at startup, from the hand-off.
pub fn set_base(base: PathBuf) {
    let _ = BASE.set(base);
}

/// The base this process took over from, if any.
pub fn base() -> Option<&'static Path> {
    BASE.get().map(PathBuf::as_path)
}

/// The facts of this process.
pub fn resolve_current() -> Option<ResolvedExe> {
    if let Some(base) = BASE.get() {
        return Some(ResolvedExe {
            command: base.clone(),
            via: ExeVia::CurrentExe,
            env: BTreeMap::new(),
        });
    }
    let appimage = std::env::var_os(ENV_APPIMAGE)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let launcher = std::env::var_os(ENV_LAUNCHER_LIB)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let current = std::env::current_exe()
        .ok()
        .and_then(|path| std::fs::canonicalize(path).ok());
    let canonicalize = |path: &Path| std::fs::canonicalize(path).ok();
    let is_file = |path: &Path| path.is_file();
    resolve_executable(&ExeFacts {
        appimage: appimage.as_deref(),
        launcher_lib: launcher.as_deref(),
        current_exe: current.as_deref(),
        canonicalize: &canonicalize,
        is_file: &is_file,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(
        appimage: Option<&'a Path>,
        launcher: Option<&'a Path>,
        current: Option<&'a Path>,
        canonicalize: &'a dyn Fn(&Path) -> Option<PathBuf>,
        is_file: &'a dyn Fn(&Path) -> bool,
    ) -> ExeFacts<'a> {
        ExeFacts {
            appimage,
            launcher_lib: launcher,
            current_exe: current,
            canonicalize,
            is_file,
        }
    }

    #[test]
    fn s042_c01_appimage_wins_and_never_gets_library_path() {
        let canon = |p: &Path| Some(p.to_path_buf());
        let any = |_: &Path| true;
        let resolved = resolve_executable(&facts(
            Some(Path::new("/home/u/Apps/Nautaz 0.6.AppImage")),
            Some(Path::new("/tmp/.mount_x/usr/lib/nautaz")),
            Some(Path::new("/tmp/.mount_x/usr/lib/nautaz/nautaz")),
            &canon,
            &any,
        ))
        .unwrap();
        assert_eq!(
            resolved.command,
            Path::new("/home/u/Apps/Nautaz 0.6.AppImage")
        );
        assert_eq!(resolved.via, ExeVia::AppImage);
        assert!(resolved.env.is_empty());
    }

    #[test]
    fn s042_c01_launcher_prefers_usr_bin_only_when_it_is_the_same_launcher() {
        let lib = Path::new("/opt/nautaz/versions/0.6.1/lib/nautaz");
        let same = |p: &Path| {
            Some(if p == Path::new(USR_BIN) {
                PathBuf::from("/opt/nautaz/versions/0.6.1/bin/nautaz")
            } else {
                p.to_path_buf()
            })
        };
        let any = |_: &Path| true;
        let current = Path::new("/opt/nautaz/versions/0.6.1/lib/nautaz/nautaz");
        let resolved =
            resolve_executable(&facts(None, Some(lib), Some(current), &same, &any)).unwrap();
        assert_eq!(resolved.command, Path::new(USR_BIN));
        assert_eq!(resolved.via, ExeVia::UsrBin);
        assert!(
            resolved.env.is_empty(),
            "the package never gets LD_LIBRARY_PATH"
        );

        let other = |p: &Path| {
            Some(if p == Path::new(USR_BIN) {
                PathBuf::from("/opt/other/bin/nautaz")
            } else {
                p.to_path_buf()
            })
        };
        let resolved =
            resolve_executable(&facts(None, Some(lib), Some(current), &other, &any)).unwrap();
        assert_eq!(
            resolved.command,
            Path::new("/opt/nautaz/versions/0.6.1/bin/nautaz")
        );
        assert_eq!(resolved.via, ExeVia::Launcher);
        let missing = |p: &Path| (p != Path::new(USR_BIN)).then(|| p.to_path_buf());
        let resolved =
            resolve_executable(&facts(None, Some(lib), Some(current), &missing, &any)).unwrap();
        assert_eq!(resolved.via, ExeVia::Launcher);
    }

    #[test]
    fn s055_e02_an_inherited_launcher_variable_does_not_name_another_installation() {
        // A terminal opened from the full package exports it to everything it starts.
        let canon = |p: &Path| Some(p.to_path_buf());
        let none = |_: &Path| false;
        let base = Path::new("/home/u/nautaz-base/bin/nautaz");
        let resolved = resolve_executable(&facts(
            None,
            Some(Path::new("/opt/nautaz/lib/nautaz")),
            Some(base),
            &canon,
            &none,
        ))
        .unwrap();
        assert_eq!(resolved.command, base);
        assert_eq!(resolved.via, ExeVia::CurrentExe);
    }

    #[test]
    fn s042_c01_development_build_adds_library_path() {
        let canon = |p: &Path| Some(p.to_path_buf());
        let cef = |p: &Path| p == Path::new("/home/u/My Repo/target/debug/libcef.so");
        let current = Path::new("/home/u/My Repo/target/debug/nautaz");
        let resolved = resolve_executable(&facts(None, None, Some(current), &canon, &cef)).unwrap();
        assert_eq!(resolved.command, current);
        assert_eq!(resolved.via, ExeVia::CurrentExe);
        assert_eq!(
            resolved.env.get("LD_LIBRARY_PATH").map(String::as_str),
            Some("/home/u/My Repo/target/debug")
        );
        let none = |_: &Path| false;
        let resolved =
            resolve_executable(&facts(None, None, Some(current), &canon, &none)).unwrap();
        assert!(resolved.env.is_empty());
        assert!(resolve_executable(&facts(None, None, None, &canon, &none)).is_none());
    }

    #[test]
    fn s042_c01_entry_shape_with_spaces_socket_and_type() {
        let mut env = BTreeMap::new();
        env.insert("LD_LIBRARY_PATH".to_string(), "/a b".to_string());
        let exe = ResolvedExe {
            command: PathBuf::from("/a b/nautaz"),
            via: ExeVia::CurrentExe,
            env,
        };
        assert_eq!(
            desired_entry(&exe, None, false),
            json!({"command": "/a b/nautaz", "args": ["mcp"], "env": {"LD_LIBRARY_PATH": "/a b"}})
        );
        let plain = ResolvedExe {
            env: BTreeMap::new(),
            ..exe
        };
        assert_eq!(
            desired_entry(&plain, Some(Path::new("/run/x y/n.sock")), true),
            json!({"type": "stdio", "command": "/a b/nautaz", "args": ["mcp", "--socket", "/run/x y/n.sock"]})
        );
    }

    #[test]
    fn s042_c01_socket_argument_only_when_not_default() {
        let default = Path::new("/run/user/1000/nautaz/nautaz.sock");
        assert_eq!(socket_arg(default, Some(default)), None);
        assert_eq!(
            socket_arg(Path::new("/tmp/n.sock"), Some(default)),
            Some(Path::new("/tmp/n.sock"))
        );
        assert_eq!(
            socket_arg(Path::new("/tmp/n.sock"), None),
            Some(Path::new("/tmp/n.sock"))
        );
    }
}
