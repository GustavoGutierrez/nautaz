//! Pure endpoint resolution and platform rules for the daemon transport.
//!
//! Everything here is platform-neutral data so it is unit-tested on every host:
//! default socket/pipe names, path length limits, the Windows pipe security
//! descriptor (SDDL), pipe flags and error-code mapping. The OS-specific
//! transports in `unix.rs` / `windows.rs` only apply these decisions.

use std::path::{Path, PathBuf};

/// Default socket file name inside the private runtime directory.
pub const SOCKET_NAME: &str = "nautaz.sock";
/// Windows named pipe namespace prefix.
pub const PIPE_PREFIX: &str = r"\\.\pipe\";
/// Maximum length of a full Windows pipe name (`\\.\pipe\` included).
pub const MAX_PIPE_NAME_CHARS: usize = 256;

/// Transport family selected by the target OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportPlatform {
    /// Linux/Android: `sun_path` is 108 bytes including the NUL terminator.
    Linux,
    /// macOS and the BSDs: `sun_path` is 104 bytes including the NUL terminator.
    Bsd,
    /// Windows: named pipes under `\\.\pipe\`.
    Windows,
}

impl TransportPlatform {
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(any(target_os = "linux", target_os = "android")) {
            Self::Linux
        } else {
            Self::Bsd
        }
    }

    /// Usable Unix socket path bytes (without the NUL terminator).
    pub const fn max_socket_path_bytes(self) -> usize {
        match self {
            Self::Linux => 107,
            Self::Bsd => 103,
            Self::Windows => MAX_PIPE_NAME_CHARS,
        }
    }

    const fn sun_path_label(self) -> &'static str {
        match self {
            Self::Linux => "Linux sun_path is 108 bytes including NUL",
            Self::Bsd => "macOS/BSD sun_path is 104 bytes including NUL",
            Self::Windows => "Windows pipe names are limited to 256 characters",
        }
    }
}

/// Typed endpoint resolution error; `code` is the stable protocol error code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointError {
    pub code: &'static str,
    pub message: String,
}

impl EndpointError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for EndpointError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// Keep a user name safe for a directory or pipe name component.
pub fn sanitize_user(user: Option<&str>) -> String {
    let value = user.unwrap_or("user");
    let cleaned: String = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(64)
        .collect();
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '.') {
        "user".to_string()
    } else {
        cleaned
    }
}

/// Best-effort current user name from the environment (`USER`, then `USERNAME`).
/// It only names the endpoint; access control comes from permissions/ACLs.
pub fn current_user_hint() -> Option<String> {
    std::env::var("USER")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var("USERNAME").ok())
        .filter(|value| !value.is_empty())
}

/// What a directory probe reports about a path (`stat`, no symlink following needed:
/// `/run/user/<uid>` is created by logind as a real directory).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirFacts {
    pub is_dir: bool,
    /// `st_mode`.
    pub mode: u32,
    /// `st_uid`.
    pub owner: u32,
}

/// Runtime directory for the default endpoint.
///
/// A non-empty `XDG_RUNTIME_DIR` wins everywhere. On Linux, when it is unset (some agent
/// hosts, like Codex, start MCP servers with a scrubbed environment), the logind directory
/// `/run/user/<uid>` is used if it is a directory owned by `uid` with mode 0700, so the
/// server finds the same socket the window or `serve` opened. macOS and Windows: unchanged.
pub fn runtime_dir_for(
    platform: TransportPlatform,
    xdg_runtime: Option<&Path>,
    uid: Option<u32>,
    probe: &dyn Fn(&Path) -> Option<DirFacts>,
) -> Option<PathBuf> {
    if let Some(xdg) = xdg_runtime.filter(|path| !path.as_os_str().is_empty()) {
        return Some(xdg.to_path_buf());
    }
    if platform != TransportPlatform::Linux {
        return None;
    }
    let uid = uid?;
    let candidate = PathBuf::from(format!("/run/user/{uid}"));
    let facts = probe(&candidate)?;
    (facts.is_dir && facts.owner == uid && facts.mode & 0o777 == 0o700).then_some(candidate)
}

/// User name that names the `<temp>/nautaz-<user>` fallback directory.
///
/// Linux: the account name (`getpwuid(getuid())`), then `$USER`, then the numeric uid, so a
/// scrubbed environment resolves the same directory. macOS keeps the environment first
/// (unchanged) with the account as fallback; Windows only uses the environment.
pub fn endpoint_user(
    platform: TransportPlatform,
    account: Option<&str>,
    env_user: Option<&str>,
    uid: Option<u32>,
) -> Option<String> {
    let account = account.filter(|value| !value.is_empty());
    let env_user = env_user.filter(|value| !value.is_empty());
    let chosen = match platform {
        TransportPlatform::Linux => account.or(env_user),
        TransportPlatform::Bsd => env_user.or(account),
        TransportPlatform::Windows => return env_user.map(str::to_owned),
    };
    chosen
        .map(str::to_owned)
        .or_else(|| uid.map(|uid| uid.to_string()))
}

/// Default Windows pipe name: `\\.\pipe\nautaz-<user>`.
pub fn default_pipe_name(user: Option<&str>) -> String {
    format!("{PIPE_PREFIX}nautaz-{}", sanitize_user(user))
}

/// Validate an explicit Windows pipe name.
pub fn validate_pipe_name(name: &str) -> Result<(), EndpointError> {
    let has_prefix = name.len() >= PIPE_PREFIX.len()
        && name[..PIPE_PREFIX.len()].eq_ignore_ascii_case(PIPE_PREFIX);
    if !has_prefix {
        return Err(EndpointError::new(
            "INVALID_ARGUMENT",
            format!(
                "on Windows --socket must be a local named pipe like {PIPE_PREFIX}nautaz-name, got {name:?}"
            ),
        ));
    }
    let tail = &name[PIPE_PREFIX.len()..];
    if tail.is_empty() || tail.contains('\\') {
        return Err(EndpointError::new(
            "INVALID_ARGUMENT",
            format!("pipe name {name:?} needs a non-empty name without backslashes"),
        ));
    }
    let chars = name.chars().count();
    if chars > MAX_PIPE_NAME_CHARS {
        return Err(EndpointError::new(
            "SOCKET_PATH_TOO_LONG",
            format!(
                "pipe name is {chars} characters; Windows allows at most {MAX_PIPE_NAME_CHARS}"
            ),
        ));
    }
    Ok(())
}

/// Check a Unix socket path against the platform `sun_path` limit.
pub fn check_socket_path_len(
    path: &Path,
    platform: TransportPlatform,
) -> Result<(), EndpointError> {
    let bytes = path.as_os_str().as_encoded_bytes().len();
    let max = platform.max_socket_path_bytes();
    if bytes > max {
        return Err(EndpointError::new(
            "SOCKET_PATH_TOO_LONG",
            format!(
                "socket path {} is {bytes} bytes; this platform allows at most {max} ({}). Pass a shorter --socket",
                path.display(),
                platform.sun_path_label()
            ),
        ));
    }
    Ok(())
}

/// Resolve the daemon endpoint.
///
/// - Explicit `--socket` wins (made absolute on Unix; must be a pipe name on Windows).
/// - Unix: `$XDG_RUNTIME_DIR/nautaz/nautaz.sock`, else `<temp>/nautaz-<user>/nautaz.sock`.
///   On macOS `<temp>` is the per-user `$TMPDIR` (`/var/folders/.../T/`), which is
///   private to the user; the `nautaz-<user>` directory is created 0700.
/// - Windows: `\\.\pipe\nautaz-<user>`; XDG/temp are ignored.
pub fn resolve_endpoint(
    platform: TransportPlatform,
    explicit: Option<&Path>,
    xdg_runtime: Option<&Path>,
    temp_dir: &Path,
    user: Option<&str>,
) -> Result<PathBuf, EndpointError> {
    if let Some(explicit) = explicit
        && explicit.as_os_str().is_empty()
    {
        return Err(EndpointError::new(
            "INVALID_ARGUMENT",
            "--socket requires a path",
        ));
    }
    if platform == TransportPlatform::Windows {
        let name = match explicit {
            Some(explicit) => explicit.to_string_lossy().into_owned(),
            None => default_pipe_name(user),
        };
        validate_pipe_name(&name)?;
        return Ok(PathBuf::from(name));
    }
    let path = if let Some(explicit) = explicit {
        std::path::absolute(explicit)
            .map_err(|error| EndpointError::new("INVALID_ARGUMENT", error.to_string()))?
    } else if let Some(runtime) = xdg_runtime.filter(|path| !path.as_os_str().is_empty()) {
        runtime.join("nautaz").join(SOCKET_NAME)
    } else {
        temp_dir
            .join(format!("nautaz-{}", sanitize_user(user)))
            .join(SOCKET_NAME)
    };
    check_socket_path_len(&path, platform)?;
    Ok(path)
}

/// Unix socket directory check: the directory must be owned by the current
/// effective user (or root, e.g. a sticky `/tmp`) and must not be writable by
/// group/others unless the sticky bit is set. `mode` is `st_mode`.
pub fn check_socket_dir(mode: u32, owner: u32, euid: u32) -> Result<(), &'static str> {
    if owner != euid && owner != 0 {
        return Err("directory is owned by another user");
    }
    let shared_write = mode & 0o022 != 0;
    let sticky = mode & 0o1000 != 0;
    if shared_write && !sticky {
        return Err("directory is writable by group/others without the sticky bit");
    }
    Ok(())
}

/// SDDL for the daemon pipe: owner is the current user and the protected DACL
/// grants GENERIC_ALL only to that user (no inherited ACEs, no Everyone,
/// no Anonymous, no network logons).
pub fn pipe_sddl(user_sid: &str) -> Result<String, EndpointError> {
    if !is_valid_sid_string(user_sid) {
        return Err(EndpointError::new(
            "SOCKET_ERROR",
            format!("invalid user SID {user_sid:?}"),
        ));
    }
    Ok(format!("O:{user_sid}D:P(A;;GA;;;{user_sid})"))
}

/// Accepts the textual SID form `S-1-<authority>(-<subauthority>)*`.
pub fn is_valid_sid_string(sid: &str) -> bool {
    let mut parts = sid.split('-');
    if parts.next() != Some("S") || parts.next() != Some("1") {
        return false;
    }
    let rest: Vec<&str> = parts.collect();
    !rest.is_empty()
        && rest.len() <= 16
        && rest.iter().all(|part| {
            !part.is_empty() && part.len() <= 20 && part.bytes().all(|b| b.is_ascii_digit())
        })
}

/// Win32 flag values used by the named pipe transport. They are duplicated
/// here (and checked against `windows-sys` on Windows builds) so the flag
/// composition is unit-tested on every host.
pub mod pipe_flags {
    pub const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
    pub const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    pub const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    pub const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    pub const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    pub const PIPE_WAIT: u32 = 0x0000_0000;
    pub const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
    pub const SECURITY_SQOS_PRESENT: u32 = 0x0010_0000;
    pub const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;

    pub const ERROR_FILE_NOT_FOUND: u32 = 2;
    pub const ERROR_ACCESS_DENIED: u32 = 5;
    pub const ERROR_PIPE_BUSY: u32 = 231;

    /// `dwOpenMode` for `CreateNamedPipeW`. The first instance claims the name
    /// (`FILE_FLAG_FIRST_PIPE_INSTANCE`), so a second daemon or a squatter fails.
    pub const fn open_mode(first_instance: bool) -> u32 {
        let base = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first_instance {
            base | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            base
        }
    }

    /// `dwPipeMode`: byte stream, blocking semantics, remote clients rejected.
    pub const fn pipe_mode() -> u32 {
        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS
    }

    /// Client `CreateFileW` flags: overlapped I/O and identification-only
    /// impersonation level, so a rogue server cannot act as the client.
    pub const fn client_flags() -> u32 {
        FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION
    }
}

/// Map a failed first `CreateNamedPipeW` to a protocol code. Windows pipes have
/// no on-disk residue, so there is no `SOCKET_STALE` equivalent: a dead daemon
/// frees the name with its last handle.
pub fn classify_pipe_create_error(raw: u32) -> &'static str {
    match raw {
        pipe_flags::ERROR_ACCESS_DENIED | pipe_flags::ERROR_PIPE_BUSY => "SOCKET_BUSY",
        _ => "SOCKET_BIND",
    }
}

/// Client-side connection failure hint, shared by every transport.
pub fn connect_hint(kind: std::io::ErrorKind) -> &'static str {
    match kind {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
            "no daemon is listening; start `nautaz serve` or pass --socket"
        }
        std::io::ErrorKind::PermissionDenied => {
            "access denied; the endpoint belongs to another user"
        }
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
            "timed out waiting for the daemon endpoint"
        }
        _ => "could not connect to the daemon",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_defaults_follow_xdg_then_private_temp() {
        let xdg = resolve_endpoint(
            TransportPlatform::Linux,
            None,
            Some(Path::new("/run/user/1000")),
            Path::new("/tmp"),
            Some("alice"),
        )
        .unwrap();
        assert_eq!(xdg, Path::new("/run/user/1000/nautaz/nautaz.sock"));

        let empty_xdg = resolve_endpoint(
            TransportPlatform::Linux,
            None,
            Some(Path::new("")),
            Path::new("/tmp"),
            Some("alice"),
        )
        .unwrap();
        assert_eq!(empty_xdg, Path::new("/tmp/nautaz-alice/nautaz.sock"));
    }

    #[test]
    fn macos_default_uses_per_user_tmpdir_without_xdg() {
        let tmpdir = Path::new("/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T");
        let path =
            resolve_endpoint(TransportPlatform::Bsd, None, None, tmpdir, Some("alice")).unwrap();
        assert_eq!(path, tmpdir.join("nautaz-alice").join(SOCKET_NAME));
        assert!(path.as_os_str().len() <= TransportPlatform::Bsd.max_socket_path_bytes());
    }

    #[test]
    fn socket_path_limits_are_platform_specific() {
        let at = |len: usize| PathBuf::from(format!("/{}", "x".repeat(len - 1)));
        assert!(check_socket_path_len(&at(103), TransportPlatform::Bsd).is_ok());
        let error = check_socket_path_len(&at(104), TransportPlatform::Bsd).unwrap_err();
        assert_eq!(error.code, "SOCKET_PATH_TOO_LONG");
        assert!(error.message.contains("104 bytes"));
        assert!(error.message.contains("macOS"));
        assert!(error.message.contains("--socket"));
        assert!(check_socket_path_len(&at(104), TransportPlatform::Linux).is_ok());
        assert!(check_socket_path_len(&at(107), TransportPlatform::Linux).is_ok());
        assert!(check_socket_path_len(&at(108), TransportPlatform::Linux).is_err());

        let long_tmp = PathBuf::from(format!("/{}", "t".repeat(90)));
        let error = resolve_endpoint(TransportPlatform::Bsd, None, None, &long_tmp, Some("alice"))
            .unwrap_err();
        assert_eq!(error.code, "SOCKET_PATH_TOO_LONG");
    }

    #[test]
    fn explicit_socket_wins_and_empty_is_rejected() {
        let explicit = resolve_endpoint(
            TransportPlatform::Linux,
            Some(Path::new("/tmp/custom.sock")),
            Some(Path::new("/run/user/1000")),
            Path::new("/tmp"),
            Some("alice"),
        )
        .unwrap();
        // `std::path::absolute` is host-specific (a Windows host prefixes a drive).
        assert!(explicit.is_absolute() && explicit.ends_with("custom.sock"));
        let error = resolve_endpoint(
            TransportPlatform::Linux,
            Some(Path::new("")),
            None,
            Path::new("/tmp"),
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
    }

    #[test]
    fn windows_pipe_name_defaults_and_validation() {
        let default = resolve_endpoint(
            TransportPlatform::Windows,
            None,
            Some(Path::new("/run/user/1000")),
            Path::new(r"C:\Temp"),
            Some(r"CORP\Alice Smith"),
        )
        .unwrap();
        assert_eq!(default, PathBuf::from(r"\\.\pipe\nautaz-CORPAliceSmith"));
        assert_eq!(default_pipe_name(None), r"\\.\pipe\nautaz-user");
        assert_eq!(default_pipe_name(Some("..")), r"\\.\pipe\nautaz-user");

        let explicit = resolve_endpoint(
            TransportPlatform::Windows,
            Some(Path::new(r"\\.\PIPE\nautaz-test")),
            None,
            Path::new(r"C:\Temp"),
            None,
        )
        .unwrap();
        assert_eq!(explicit, PathBuf::from(r"\\.\PIPE\nautaz-test"));

        for bad in [
            r"C:\Temp\nautaz.sock",
            r"\\.\pipe\",
            r"\\.\pipe\a\b",
            r"\\server\pipe\x",
        ] {
            assert_eq!(
                validate_pipe_name(bad).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{bad}"
            );
        }
        let long = format!(r"\\.\pipe\{}", "n".repeat(MAX_PIPE_NAME_CHARS));
        assert_eq!(
            validate_pipe_name(&long).unwrap_err().code,
            "SOCKET_PATH_TOO_LONG"
        );
        let max = format!(
            r"\\.\pipe\{}",
            "n".repeat(MAX_PIPE_NAME_CHARS - PIPE_PREFIX.len())
        );
        assert!(validate_pipe_name(&max).is_ok());
    }

    #[test]
    fn socket_dir_must_be_private_or_sticky() {
        assert!(check_socket_dir(0o040700, 1000, 1000).is_ok());
        assert!(check_socket_dir(0o041777, 0, 1000).is_ok(), "sticky /tmp");
        assert!(check_socket_dir(0o040755, 1000, 1000).is_ok());
        assert!(
            check_socket_dir(0o040700, 1001, 1000).is_err(),
            "foreign owner"
        );
        assert!(
            check_socket_dir(0o040777, 1000, 1000).is_err(),
            "world writable"
        );
        assert!(
            check_socket_dir(0o040770, 0, 1000).is_err(),
            "group writable"
        );
    }

    #[test]
    fn pipe_descriptor_restricts_access_to_the_user() {
        let sid = "S-1-5-21-1004336348-1177238915-682003330-512";
        assert_eq!(
            pipe_sddl(sid).unwrap(),
            format!("O:{sid}D:P(A;;GA;;;{sid})")
        );
        let sddl = pipe_sddl(sid).unwrap();
        assert!(!sddl.contains(";WD)"), "no Everyone");
        assert!(!sddl.contains(";AN)"), "no Anonymous");
        assert!(sddl.contains("D:P"), "protected DACL, no inheritance");
        for bad in [
            "",
            "S-1",
            "S-1-",
            "S-2-5",
            "WD",
            "S-1-5-x",
            "S-1-5-21)(A;;GA;;;WD",
        ] {
            assert!(pipe_sddl(bad).is_err(), "{bad}");
        }
        assert!(is_valid_sid_string("S-1-5-18"));
    }

    #[test]
    fn pipe_flags_reject_remote_clients_and_claim_the_first_instance() {
        use pipe_flags::*;
        assert_ne!(pipe_mode() & PIPE_REJECT_REMOTE_CLIENTS, 0);
        assert_ne!(open_mode(true) & FILE_FLAG_FIRST_PIPE_INSTANCE, 0);
        assert_eq!(open_mode(false) & FILE_FLAG_FIRST_PIPE_INSTANCE, 0);
        assert_ne!(open_mode(false) & FILE_FLAG_OVERLAPPED, 0);
        assert_eq!(open_mode(false) & PIPE_ACCESS_DUPLEX, PIPE_ACCESS_DUPLEX);
        assert_eq!(
            client_flags() & SECURITY_SQOS_PRESENT,
            SECURITY_SQOS_PRESENT
        );
        assert_eq!(
            client_flags() & SECURITY_IDENTIFICATION,
            SECURITY_IDENTIFICATION
        );
    }

    #[test]
    fn error_mapping_is_stable() {
        assert_eq!(classify_pipe_create_error(5), "SOCKET_BUSY");
        assert_eq!(classify_pipe_create_error(231), "SOCKET_BUSY");
        assert_eq!(classify_pipe_create_error(87), "SOCKET_BIND");
        assert!(connect_hint(std::io::ErrorKind::NotFound).contains("nautaz serve"));
        assert!(connect_hint(std::io::ErrorKind::ConnectionRefused).contains("nautaz serve"));
        assert!(connect_hint(std::io::ErrorKind::PermissionDenied).contains("another user"));
        assert!(connect_hint(std::io::ErrorKind::TimedOut).contains("timed out"));
    }

    fn probe_with(
        entries: &'static [(&'static str, DirFacts)],
    ) -> impl Fn(&Path) -> Option<DirFacts> {
        move |path: &Path| {
            entries
                .iter()
                .find(|(name, _)| Path::new(name) == path)
                .map(|(_, facts)| *facts)
        }
    }

    const PRIVATE_1000: DirFacts = DirFacts {
        is_dir: true,
        mode: 0o040700,
        owner: 1000,
    };

    #[test]
    fn s042_scrubbed_env_finds_the_login_runtime_dir() {
        // Codex starts MCP servers without XDG_RUNTIME_DIR: the logind directory still wins.
        let probe = probe_with(&[("/run/user/1000", PRIVATE_1000)]);
        assert_eq!(
            runtime_dir_for(TransportPlatform::Linux, None, Some(1000), &probe),
            Some(PathBuf::from("/run/user/1000"))
        );
        assert_eq!(
            runtime_dir_for(
                TransportPlatform::Linux,
                Some(Path::new("")),
                Some(1000),
                &probe
            ),
            Some(PathBuf::from("/run/user/1000")),
            "an empty XDG_RUNTIME_DIR counts as unset"
        );
        // An explicit XDG_RUNTIME_DIR is kept as is.
        assert_eq!(
            runtime_dir_for(
                TransportPlatform::Linux,
                Some(Path::new("/custom/rt")),
                Some(1000),
                &probe
            ),
            Some(PathBuf::from("/custom/rt"))
        );
    }

    #[test]
    fn s042_login_runtime_dir_must_be_private_and_ours() {
        let cases: [(&str, DirFacts); 4] = [
            ("missing", PRIVATE_1000),
            (
                "foreign owner",
                DirFacts {
                    owner: 1001,
                    ..PRIVATE_1000
                },
            ),
            (
                "group readable",
                DirFacts {
                    mode: 0o040750,
                    ..PRIVATE_1000
                },
            ),
            (
                "not a directory",
                DirFacts {
                    is_dir: false,
                    ..PRIVATE_1000
                },
            ),
        ];
        for (label, facts) in cases {
            let probe = |path: &Path| {
                (label != "missing" && path == Path::new("/run/user/1000")).then_some(facts)
            };
            assert_eq!(
                runtime_dir_for(TransportPlatform::Linux, None, Some(1000), &probe),
                None,
                "{label}"
            );
        }
        let probe = probe_with(&[("/run/user/1000", PRIVATE_1000)]);
        assert_eq!(
            runtime_dir_for(TransportPlatform::Linux, None, None, &probe),
            None,
            "unknown uid"
        );
    }

    #[test]
    fn s042_runtime_dir_probe_is_linux_only() {
        let probe = |_: &Path| Some(PRIVATE_1000);
        for platform in [TransportPlatform::Bsd, TransportPlatform::Windows] {
            assert_eq!(runtime_dir_for(platform, None, Some(1000), &probe), None);
            assert_eq!(
                runtime_dir_for(platform, Some(Path::new("/x")), Some(1000), &probe),
                Some(PathBuf::from("/x"))
            );
        }
    }

    #[test]
    fn s042_endpoint_user_prefers_the_account_on_linux() {
        use TransportPlatform::*;
        assert_eq!(
            endpoint_user(Linux, Some("alice"), None, Some(1000)).as_deref(),
            Some("alice"),
            "scrubbed env still names the account"
        );
        assert_eq!(
            endpoint_user(Linux, Some("alice"), Some("mallory"), Some(1000)).as_deref(),
            Some("alice")
        );
        assert_eq!(
            endpoint_user(Linux, None, Some("bob"), Some(1000)).as_deref(),
            Some("bob")
        );
        assert_eq!(
            endpoint_user(Linux, None, None, Some(1000)).as_deref(),
            Some("1000")
        );
        assert_eq!(endpoint_user(Linux, None, None, None), None);
        // macOS keeps the environment first; the account is only a fallback.
        assert_eq!(
            endpoint_user(Bsd, Some("alice"), Some("bob"), Some(501)).as_deref(),
            Some("bob")
        );
        assert_eq!(
            endpoint_user(Bsd, Some("alice"), None, Some(501)).as_deref(),
            Some("alice")
        );
        // Windows: only USERNAME/USER, as before.
        assert_eq!(
            endpoint_user(Windows, Some("alice"), Some("Bob"), None).as_deref(),
            Some("Bob")
        );
        assert_eq!(endpoint_user(Windows, Some("alice"), None, None), None);
    }

    #[test]
    fn s042_scrubbed_and_live_resolution_agree_on_linux() {
        let probe = probe_with(&[("/run/user/1000", PRIVATE_1000)]);
        let live_rt = runtime_dir_for(
            TransportPlatform::Linux,
            Some(Path::new("/run/user/1000")),
            Some(1000),
            &probe,
        );
        let scrubbed_rt = runtime_dir_for(TransportPlatform::Linux, None, Some(1000), &probe);
        let resolve = |rt: Option<PathBuf>| {
            resolve_endpoint(
                TransportPlatform::Linux,
                None,
                rt.as_deref(),
                Path::new("/tmp"),
                Some("alice"),
            )
            .unwrap()
        };
        assert_eq!(resolve(live_rt), resolve(scrubbed_rt));
    }

    #[test]
    fn user_names_are_sanitized() {
        assert_eq!(sanitize_user(Some("alice")), "alice");
        assert_eq!(sanitize_user(Some("a/b\\c")), "abc");
        assert_eq!(sanitize_user(Some("")), "user");
        assert_eq!(sanitize_user(Some("...")), "user");
        assert_eq!(sanitize_user(Some(&"x".repeat(100))).len(), 64);
    }
}
