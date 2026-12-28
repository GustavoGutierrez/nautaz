//! Spec 044-A «Informes»: pure parts of the «Buscar…» logo chooser (TDD).
//!
//! The window asks the system for a file in this order: the XDG Desktop Portal
//! (`org.freedesktop.portal.FileChooser.OpenFile` over D-Bus), then `zenity`, then
//! `kdialog`; with none of them the button stays disabled and the path is typed. This
//! module decides which one is used, builds their filters and arguments (argv, never a
//! shell) and turns what they answer (a portal `Response`, a dialog's exit status and
//! standard output, a `file://` URI) into a local path, a cancel or a translated error.
//! The D-Bus calls and processes live in [`crate::file_chooser`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A system file chooser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Portal,
    Zenity,
    Kdialog,
}

impl Backend {
    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Portal => "portal",
            Backend::Zenity => "zenity",
            Backend::Kdialog => "kdialog",
        }
    }
}

/// `NAUTAZ_FILE_CHOOSER`: `portal`, `zenity`, `kdialog` (only that one, if present),
/// `none` (no chooser: the person types the path); anything else is automatic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preference {
    Auto,
    Only(Backend),
    Off,
}

pub fn parse_preference(value: Option<&str>) -> Preference {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("portal") => Preference::Only(Backend::Portal),
        Some("zenity") => Preference::Only(Backend::Zenity),
        Some("kdialog") => Preference::Only(Backend::Kdialog),
        Some("none" | "off" | "0") => Preference::Off,
        _ => Preference::Auto,
    }
}

/// What the machine offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub portal: bool,
    pub zenity: bool,
    pub kdialog: bool,
}

impl Offer {
    fn has(self, backend: Backend) -> bool {
        match backend {
            Backend::Portal => self.portal,
            Backend::Zenity => self.zenity,
            Backend::Kdialog => self.kdialog,
        }
    }
}

/// The chooser the button uses (`None`: disabled, type the path).
pub fn choose_backend(preference: Preference, offer: Offer) -> Option<Backend> {
    match preference {
        Preference::Off => None,
        Preference::Only(backend) => offer.has(backend).then_some(backend),
        Preference::Auto => [Backend::Portal, Backend::Zenity, Backend::Kdialog]
            .into_iter()
            .find(|b| offer.has(*b)),
    }
}

/// What a chooser answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// An absolute local path (UTF-8: the field is text).
    Picked(String),
    /// Closed without choosing: the field is left as it was.
    Cancelled,
    /// A file that is not on this computer (`sftp://`, `smb://`, a remote host…).
    NotLocal(String),
    /// The name is not valid UTF-8 and cannot be shown in the field.
    NotUtf8,
    /// The chooser failed (short technical reason, never shown alone).
    Failed(String),
}

/// `file://` URI (as the portal returns them) to an absolute local path.
pub fn uri_to_path(uri: &str) -> Outcome {
    let uri = uri.trim();
    let Some((scheme, rest)) = uri.split_once(':') else {
        return Outcome::Failed("not a URI".into());
    };
    if !scheme.eq_ignore_ascii_case("file") {
        return Outcome::NotLocal(scheme.to_ascii_lowercase());
    }
    let Some(rest) = rest.strip_prefix("//") else {
        return Outcome::Failed("not a URI".into());
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => return Outcome::Failed("no path".into()),
    };
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
        return Outcome::NotLocal(format!("file://{host}"));
    }
    // A query or fragment is never part of a local file name.
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let Some(bytes) = percent_decode(path) else {
        return Outcome::Failed("bad percent-encoding".into());
    };
    if bytes.contains(&0) {
        return Outcome::Failed("NUL in the path".into());
    }
    match String::from_utf8(bytes) {
        Ok(path) => absolute(path),
        Err(_) => Outcome::NotUtf8,
    }
}

fn percent_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

fn absolute(path: String) -> Outcome {
    if path.starts_with('/') && path.len() > 1 {
        Outcome::Picked(path)
    } else {
        Outcome::Failed("not an absolute path".into())
    }
}

/// The portal `Response` signal: `0` chosen (`uris`), `1` cancelled by the person, `2`
/// ended another way (closed by us, the dialog went away): both leave the field.
pub fn portal_outcome(response: u32, uris: &[String]) -> Outcome {
    match response {
        0 => match uris.first() {
            Some(uri) => uri_to_path(uri),
            None => Outcome::Cancelled,
        },
        1 | 2 => Outcome::Cancelled,
        other => Outcome::Failed(format!("portal response {other}")),
    }
}

/// `zenity --file-selection` / `kdialog --getopenfilename`: exit `0` prints the path and a
/// newline, `1` is a cancel, anything else (or a signal) a failure.
pub fn dialog_outcome(exit: Option<i32>, stdout: &[u8]) -> Outcome {
    match exit {
        Some(0) => {
            let line = stdout.strip_suffix(b"\n").unwrap_or(stdout);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if line.is_empty() {
                return Outcome::Cancelled;
            }
            if line.contains(&b'\n') || line.contains(&0) {
                return Outcome::Failed("unexpected output".into());
            }
            match String::from_utf8(line.to_vec()) {
                Ok(path) => absolute(path),
                Err(_) => Outcome::NotUtf8,
            }
        }
        Some(1) => Outcome::Cancelled,
        Some(code) => Outcome::Failed(format!("exit status {code}")),
        None => Outcome::Failed("killed".into()),
    }
}

/// A simulated answer (`ui.reportBrands` hook): `cancel`, a URI or a path.
pub fn simulated_outcome(result: &str) -> Outcome {
    if result == "cancel" {
        Outcome::Cancelled
    } else if result.contains("://") {
        uri_to_path(result)
    } else {
        absolute(result.to_owned())
    }
}

/// Logo formats the report accepts (see `sniff_brand_logo`).
pub const IMAGE_MIME: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/svg+xml"];
pub const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "svg"];

/// Glob patterns for the image filter, lower and upper case (GTK 3 globs are
/// case-sensitive).
pub fn image_globs() -> Vec<String> {
    IMAGE_EXTENSIONS
        .iter()
        .flat_map(|e| [format!("*.{e}"), format!("*.{}", e.to_ascii_uppercase())])
        .collect()
}

/// One portal filter: `(label, [(0 glob | 1 MIME, pattern)])`, the `(sa(us))` type.
pub type PortalFilter = (String, Vec<(u32, String)>);

/// Portal filters: the images (by MIME type, so the case of the extension does not
/// matter) first and selected, then every file.
pub fn portal_filters(pick: Pick, wanted: &str, all: &str) -> Vec<PortalFilter> {
    let patterns = match pick {
        Pick::Json => pick.globs().into_iter().map(|glob| (0, glob)).collect(),
        Pick::Image | Pick::Folder => IMAGE_MIME.iter().map(|m| (1, (*m).to_owned())).collect(),
    };
    vec![
        (wanted.to_owned(), patterns),
        (all.to_owned(), vec![(0, "*".to_owned())]),
    ]
}

/// What the person picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Image,
    /// Spec 056: an engine's signed descriptor or a public key.
    Json,
    /// Spec 042-A: the project of «Conectar mi agente»; no file filters then.
    Folder,
}

impl Pick {
    fn globs(self) -> Vec<String> {
        match self {
            Pick::Json => vec!["*.json".into(), "*.JSON".into()],
            Pick::Image | Pick::Folder => image_globs(),
        }
    }
}

/// Labels and the start folder shared by every chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub title: String,
    pub accept: String,
    /// Name of the filter for the files of `pick`.
    pub wanted: String,
    pub all: String,
    pub start: Option<PathBuf>,
    /// X11 window id of the Nautaz window (the portal's `parent_window`).
    pub parent_xid: Option<u32>,
    pub pick: Pick,
}

/// `parent_window` of the portal: `x11:<hex id>`, or empty when unknown (Wayland).
pub fn parent_window(xid: Option<u32>) -> String {
    xid.map(|id| format!("x11:{id:x}")).unwrap_or_default()
}

/// The portal's `current_folder` (`ay`): the path bytes and a final NUL.
pub fn portal_folder(path: &Path) -> Vec<u8> {
    let mut bytes = path.as_os_str().as_encoded_bytes().to_vec();
    bytes.push(0);
    bytes
}

/// `zenity` argv (without the program). Filter labels never contain `|` (it separates
/// the name from the patterns).
pub fn zenity_args(request: &Request) -> Vec<OsString> {
    let clean = |s: &str| s.replace('|', "/");
    let mut args: Vec<OsString> = vec![
        "--file-selection".into(),
        "--modal".into(),
        format!("--title={}", request.title).into(),
    ];
    if request.pick == Pick::Folder {
        args.push("--directory".into());
    } else {
        args.push(
            format!(
                "--file-filter={} | {}",
                clean(&request.wanted),
                request.pick.globs().join(" ")
            )
            .into(),
        );
        args.push(format!("--file-filter={} | *", clean(&request.all)).into());
    }
    if let Some(start) = &request.start {
        // A trailing slash opens the folder itself.
        let mut arg = OsString::from("--filename=");
        arg.push(start.as_os_str());
        arg.push("/");
        args.push(arg);
    }
    args
}

/// `kdialog` argv (without the program): KDE filter syntax, one `patterns|label` per line.
pub fn kdialog_args(request: &Request) -> Vec<OsString> {
    let clean = |s: &str| s.replace(['|', '\n'], " ");
    let mut args: Vec<OsString> = vec!["--title".into(), request.title.clone().into()];
    if let Some(xid) = request.parent_xid {
        args.push("--attach".into());
        args.push(xid.to_string().into());
    }
    args.push(if request.pick == Pick::Folder {
        "--getexistingdirectory".into()
    } else {
        "--getopenfilename".into()
    });
    args.push(
        request
            .start
            .as_ref()
            .map(|p| p.as_os_str().to_owned())
            .unwrap_or_else(|| ".".into()),
    );
    if request.pick == Pick::Folder {
        return args;
    }
    args.push(
        format!(
            "{}|{}\n*|{}",
            request.pick.globs().join(" "),
            clean(&request.wanted),
            clean(&request.all)
        )
        .into(),
    );
    args
}

/// Object path of the portal `Request` for a `handle_token` (known before calling
/// `OpenFile`, so the `Response` signal is never missed).
pub fn request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

/// `XDG_PICTURES_DIR` from `~/.config/user-dirs.dirs` (`"$HOME/Imágenes"` or an absolute
/// path); `$HOME` itself means «not set».
pub fn pictures_dir(user_dirs: &str, home: &Path) -> Option<PathBuf> {
    for line in user_dirs.lines() {
        let line = line.trim();
        let Some(value) = line.strip_prefix("XDG_PICTURES_DIR=") else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        let path = if let Some(rest) = value.strip_prefix("$HOME") {
            let rest = rest.trim_start_matches('/');
            if rest.is_empty() {
                return None;
            }
            home.join(rest)
        } else if value.starts_with('/') {
            PathBuf::from(value)
        } else {
            return None;
        };
        return (path != home).then_some(path);
    }
    None
}

/// Where the chooser starts: the folder of the path already in the field, else the
/// pictures folder, else nothing (the chooser's own default). Only existing folders.
pub fn start_folder(
    current: &str,
    pictures: Option<PathBuf>,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let current = current.trim();
    if current.starts_with('/')
        && let Some(parent) = Path::new(current).parent()
        && parent != Path::new("/")
        && is_dir(parent)
    {
        return Some(parent.to_path_buf());
    }
    pictures.filter(|p| is_dir(p))
}

/// Spec 042-A: where a folder chooser starts: the folder already in the field, else its
/// parent, else the home folder. Only existing folders.
pub fn folder_start(
    current: &str,
    home: Option<PathBuf>,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let current = current.trim();
    if current.starts_with('/') {
        let path = Path::new(current);
        if is_dir(path) {
            return Some(path.to_path_buf());
        }
        if let Some(parent) = path.parent().filter(|p| *p != Path::new("/") && is_dir(p)) {
            return Some(parent.to_path_buf());
        }
    }
    home.filter(|h| is_dir(h))
}

/// Whether a chooser answer still belongs to the editor: the same brand is selected and
/// it is not the read-only built-in one.
pub fn applies_to(started_for: Option<&str>, selected: Option<&str>, builtin: bool) -> bool {
    !builtin && started_for == selected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preference_and_backend_choice() {
        assert_eq!(parse_preference(None), Preference::Auto);
        assert_eq!(parse_preference(Some("")), Preference::Auto);
        assert_eq!(
            parse_preference(Some(" Zenity ")),
            Preference::Only(Backend::Zenity)
        );
        assert_eq!(parse_preference(Some("none")), Preference::Off);
        let all = Offer {
            portal: true,
            zenity: true,
            kdialog: true,
        };
        assert_eq!(choose_backend(Preference::Auto, all), Some(Backend::Portal));
        let no_portal = Offer {
            portal: false,
            ..all
        };
        assert_eq!(
            choose_backend(Preference::Auto, no_portal),
            Some(Backend::Zenity)
        );
        let only_kde = Offer {
            kdialog: true,
            ..Offer::default()
        };
        assert_eq!(
            choose_backend(Preference::Auto, only_kde),
            Some(Backend::Kdialog)
        );
        assert_eq!(choose_backend(Preference::Auto, Offer::default()), None);
        assert_eq!(choose_backend(Preference::Off, all), None);
        assert_eq!(
            choose_backend(Preference::Only(Backend::Kdialog), only_kde),
            Some(Backend::Kdialog)
        );
        // A forced chooser that is missing is no chooser (never another one).
        assert_eq!(
            choose_backend(Preference::Only(Backend::Zenity), only_kde),
            None
        );
    }

    #[test]
    fn file_uris_decode_to_local_paths() {
        assert_eq!(
            uri_to_path("file:///home/ana/Im%C3%A1genes/logo%20final.png"),
            Outcome::Picked("/home/ana/Imágenes/logo final.png".into())
        );
        assert_eq!(
            uri_to_path("FILE://localhost/tmp/a.svg"),
            Outcome::Picked("/tmp/a.svg".into())
        );
        assert_eq!(
            uri_to_path("file:///tmp/100%25.png"),
            Outcome::Picked("/tmp/100%.png".into())
        );
        // Unencoded UTF-8 (some portals) passes through.
        assert_eq!(
            uri_to_path("file:///tmp/ñ.png"),
            Outcome::Picked("/tmp/ñ.png".into())
        );
        assert_eq!(
            uri_to_path("file:///tmp/a.png#frag"),
            Outcome::Picked("/tmp/a.png".into())
        );
    }

    #[test]
    fn other_schemes_and_hosts_are_not_local() {
        assert_eq!(
            uri_to_path("sftp://server/home/a.png"),
            Outcome::NotLocal("sftp".into())
        );
        assert_eq!(
            uri_to_path("SMB://nas/share/a.png"),
            Outcome::NotLocal("smb".into())
        );
        assert_eq!(
            uri_to_path("file://nas/share/a.png"),
            Outcome::NotLocal("file://nas".into())
        );
    }

    #[test]
    fn malformed_uris_fail() {
        assert!(matches!(uri_to_path("no-scheme"), Outcome::Failed(_)));
        assert!(matches!(uri_to_path("file:/tmp/a.png"), Outcome::Failed(_)));
        assert!(matches!(uri_to_path("file://"), Outcome::Failed(_)));
        assert!(matches!(uri_to_path("file:///tmp/%zz"), Outcome::Failed(_)));
        assert!(matches!(uri_to_path("file:///tmp/%4"), Outcome::Failed(_)));
        assert!(matches!(
            uri_to_path("file:///tmp/a%00b"),
            Outcome::Failed(_)
        ));
        assert!(matches!(uri_to_path("file:///"), Outcome::Failed(_)));
        assert_eq!(uri_to_path("file:///tmp/%FF.png"), Outcome::NotUtf8);
    }

    #[test]
    fn portal_responses() {
        let uris = vec!["file:///tmp/logo.png".to_owned()];
        assert_eq!(
            portal_outcome(0, &uris),
            Outcome::Picked("/tmp/logo.png".into())
        );
        assert_eq!(portal_outcome(1, &uris), Outcome::Cancelled);
        assert_eq!(portal_outcome(2, &[]), Outcome::Cancelled);
        assert_eq!(portal_outcome(0, &[]), Outcome::Cancelled);
        assert!(matches!(portal_outcome(7, &[]), Outcome::Failed(_)));
        assert_eq!(
            portal_outcome(0, &["sftp://h/a.png".to_owned()]),
            Outcome::NotLocal("sftp".into())
        );
    }

    #[test]
    fn dialog_output() {
        assert_eq!(
            dialog_outcome(Some(0), b"/home/ana/logo final.png\n"),
            Outcome::Picked("/home/ana/logo final.png".into())
        );
        // Spaces at the end of a name are kept; only the newline goes.
        assert_eq!(
            dialog_outcome(Some(0), b"/tmp/a.png \n"),
            Outcome::Picked("/tmp/a.png ".into())
        );
        assert_eq!(
            dialog_outcome(Some(0), "/tmp/ñ.svg\r\n".as_bytes()),
            Outcome::Picked("/tmp/ñ.svg".into())
        );
        assert_eq!(dialog_outcome(Some(1), b""), Outcome::Cancelled);
        assert_eq!(dialog_outcome(Some(0), b"\n"), Outcome::Cancelled);
        assert!(matches!(dialog_outcome(Some(5), b""), Outcome::Failed(_)));
        assert!(matches!(dialog_outcome(None, b""), Outcome::Failed(_)));
        assert!(matches!(
            dialog_outcome(Some(0), b"/a.png\n/b.png\n"),
            Outcome::Failed(_)
        ));
        assert!(matches!(
            dialog_outcome(Some(0), b"relative.png\n"),
            Outcome::Failed(_)
        ));
        assert_eq!(
            dialog_outcome(Some(0), b"/tmp/\xff.png\n"),
            Outcome::NotUtf8
        );
    }

    #[test]
    fn simulated_answers() {
        assert_eq!(simulated_outcome("cancel"), Outcome::Cancelled);
        assert_eq!(
            simulated_outcome("/tmp/a.png"),
            Outcome::Picked("/tmp/a.png".into())
        );
        assert_eq!(
            simulated_outcome("file:///tmp/a%20b.png"),
            Outcome::Picked("/tmp/a b.png".into())
        );
        assert_eq!(
            simulated_outcome("smb://nas/a.png"),
            Outcome::NotLocal("smb".into())
        );
        assert!(matches!(simulated_outcome("a.png"), Outcome::Failed(_)));
    }

    #[test]
    fn filters_cover_the_logo_formats() {
        let filters = portal_filters(
            Pick::Image,
            "Imágenes (PNG, JPEG, WebP, SVG)",
            "Todos los archivos",
        );
        assert_eq!(filters.len(), 2);
        assert_eq!(filters[0].0, "Imágenes (PNG, JPEG, WebP, SVG)");
        let mimes: Vec<&str> = filters[0].1.iter().map(|(_, m)| m.as_str()).collect();
        assert_eq!(mimes, IMAGE_MIME);
        assert!(filters[0].1.iter().all(|(kind, _)| *kind == 1));
        assert_eq!(filters[1].1, vec![(0, "*".to_owned())]);
        let globs = image_globs();
        for glob in [
            "*.png", "*.PNG", "*.jpg", "*.jpeg", "*.JPEG", "*.webp", "*.svg",
        ] {
            assert!(globs.iter().any(|g| g == glob), "{glob}");
        }
    }

    fn request() -> Request {
        Request {
            title: "Elegir el logotipo | emisor".into(),
            accept: "Elegir".into(),
            wanted: "Imágenes (PNG, JPEG, WebP, SVG)".into(),
            all: "Todos los archivos".into(),
            start: Some(PathBuf::from("/home/ana/Imágenes")),
            parent_xid: Some(0x3a0_0007),
            pick: Pick::Image,
        }
    }

    #[test]
    fn s042_folder_chooser_starts_in_the_typed_folder() {
        let dirs = [
            "/home/ana",
            "/home/ana/Mis proyectos",
            "/home/ana/Mis proyectos/web",
        ];
        let is_dir = |p: &Path| dirs.iter().any(|d| Path::new(d) == p);
        let home = Some(PathBuf::from("/home/ana"));
        assert_eq!(
            folder_start("/home/ana/Mis proyectos/web", home.clone(), is_dir),
            Some(PathBuf::from("/home/ana/Mis proyectos/web"))
        );
        assert_eq!(
            folder_start(" /home/ana/Mis proyectos/nuevo ", home.clone(), is_dir),
            Some(PathBuf::from("/home/ana/Mis proyectos"))
        );
        assert_eq!(folder_start("relativa", home.clone(), is_dir), home);
        assert_eq!(folder_start("", None, is_dir), None);
    }

    #[test]
    fn s042_folder_choosers_have_no_file_filters() {
        let mut folder = request();
        folder.pick = Pick::Folder;
        folder.start = Some(PathBuf::from("/home/ana/Mis proyectos"));
        let args: Vec<String> = zenity_args(&folder)
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert!(args.contains(&"--directory".to_owned()));
        assert!(!args.iter().any(|a| a.starts_with("--file-filter")));
        assert!(args.contains(&"--filename=/home/ana/Mis proyectos/".to_owned()));
        let args: Vec<String> = kdialog_args(&folder)
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(args[4], "--getexistingdirectory");
        assert_eq!(args[5], "/home/ana/Mis proyectos");
        assert_eq!(args.len(), 6);
    }

    #[test]
    fn m15_json_choosers_offer_json_files_first() {
        let filters = portal_filters(Pick::Json, "JSON", "Todos");
        assert_eq!(filters[0].1[0], (0, "*.json".to_owned()));
        assert_eq!(filters[1].1, [(0, "*".to_owned())]);
        let mut json = request();
        json.pick = Pick::Json;
        json.wanted = "JSON".into();
        let args = zenity_args(&json);
        assert!(args.contains(&"--file-filter=JSON | *.json *.JSON".into()));
    }

    #[test]
    fn zenity_and_kdialog_argv() {
        let args: Vec<String> = zenity_args(&request())
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(args[0], "--file-selection");
        assert!(args.contains(&"--title=Elegir el logotipo | emisor".to_owned()));
        assert!(args.iter().any(|a| {
            a.starts_with("--file-filter=Imágenes (PNG, JPEG, WebP, SVG) | *.png *.PNG *.jpg")
        }));
        assert!(args.contains(&"--file-filter=Todos los archivos | *".to_owned()));
        assert!(args.contains(&"--filename=/home/ana/Imágenes/".to_owned()));
        let mut no_start = request();
        no_start.start = None;
        assert!(
            !zenity_args(&no_start)
                .iter()
                .any(|a| a.to_string_lossy().starts_with("--filename"))
        );

        let args: Vec<String> = kdialog_args(&request())
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(&args[..2], ["--title", "Elegir el logotipo | emisor"]);
        assert_eq!(&args[2..4], ["--attach", &0x3a0_0007u32.to_string()]);
        assert_eq!(args[4], "--getopenfilename");
        assert_eq!(args[5], "/home/ana/Imágenes");
        assert!(args[6].starts_with("*.png *.PNG"));
        assert!(args[6].ends_with("|Imágenes (PNG, JPEG, WebP, SVG)\n*|Todos los archivos"));
        let mut bare = request();
        bare.start = None;
        bare.parent_xid = None;
        let args = kdialog_args(&bare);
        assert_eq!(args[2], "--getopenfilename");
        assert_eq!(args[3], ".");
    }

    #[test]
    fn portal_plumbing() {
        assert_eq!(
            request_path(":1.234", "nautaz7"),
            "/org/freedesktop/portal/desktop/request/1_234/nautaz7"
        );
        assert_eq!(parent_window(Some(0x3a0_0007)), "x11:3a00007");
        assert_eq!(parent_window(None), "");
        assert_eq!(portal_folder(Path::new("/tmp/a")), b"/tmp/a\0".to_vec());
    }

    #[test]
    fn pictures_folder_from_user_dirs() {
        let home = Path::new("/home/ana");
        let dirs = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Escritorio\"\nXDG_PICTURES_DIR=\"$HOME/Imágenes\"\n";
        assert_eq!(
            pictures_dir(dirs, home),
            Some(PathBuf::from("/home/ana/Imágenes"))
        );
        assert_eq!(
            pictures_dir("XDG_PICTURES_DIR=\"/data/fotos\"", home),
            Some(PathBuf::from("/data/fotos"))
        );
        assert_eq!(pictures_dir("XDG_PICTURES_DIR=\"$HOME/\"", home), None);
        assert_eq!(pictures_dir("XDG_PICTURES_DIR=\"$HOME\"", home), None);
        assert_eq!(pictures_dir("XDG_PICTURES_DIR=\"fotos\"", home), None);
        assert_eq!(pictures_dir("", home), None);
    }

    #[test]
    fn start_folder_prefers_the_current_path() {
        let pics = Some(PathBuf::from("/home/ana/Imágenes"));
        let exists = |p: &Path| p.starts_with("/home/ana");
        assert_eq!(
            start_folder("/home/ana/logos/a.png", pics.clone(), exists),
            Some(PathBuf::from("/home/ana/logos"))
        );
        // A folder that does not exist falls back to the pictures folder.
        assert_eq!(
            start_folder("/srv/x/a.png", pics.clone(), exists),
            pics.clone()
        );
        assert_eq!(start_folder("", pics.clone(), exists), pics.clone());
        assert_eq!(start_folder("relative.png", pics.clone(), exists), pics);
        assert_eq!(start_folder("", Some(PathBuf::from("/nope")), exists), None);
        assert_eq!(start_folder("/a.png", None, |_| true), None);
    }

    #[test]
    fn answers_apply_only_to_the_brand_they_were_asked_for() {
        assert!(applies_to(Some("acme"), Some("acme"), false));
        assert!(applies_to(None, None, false));
        assert!(!applies_to(Some("acme"), Some("globex"), false));
        assert!(!applies_to(Some("acme"), Some("acme"), true));
    }
}
