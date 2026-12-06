//! Spec 019: the user's system `ffmpeg` as the optional H.264 encoder of recordings.
//!
//! Nautaz never bundles ffmpeg or an H.264 encoder: it looks for `ffmpeg` (absolute
//! `NAUTAZ_FFMPEG`, else `PATH`), lists its encoders once and picks one by preference
//! (`libopenh264`, `libx264`, then the hardware `h264_nvenc`/`h264_qsv`). The recorder
//! spawns it with an argv (never a shell) and streams raw I420 frames to its stdin.
//! Detection is pure parsing plus one cached probe per process.

use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ENV_FFMPEG: &str = "NAUTAZ_FFMPEG";
/// Preferred H.264 encoders, first wins. VAAPI/V4L2/OMX need device setup and filters
/// and are not used.
pub const H264_PREFERENCE: [&str; 4] = ["libopenh264", "libx264", "h264_nvenc", "h264_qsv"];
/// `ffmpeg -encoders` can take several seconds on a loaded machine (6.4 s measured at
/// load 14); a timeout is reported as transient and probed again later.
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a just-written ffmpeg may stay busy (`ETXTBSY`) before giving up.
const SPAWN_BUSY_RETRY: Duration = Duration::from_secs(2);

/// `name` in `path_var` (colon-separated), the first entry where `is_executable` holds.
pub fn find_in_path(
    name: &str,
    path_var: Option<&OsStr>,
    is_executable: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    std::env::split_paths(path_var?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

/// Video encoders of `ffmpeg -hide_banner -encoders` that produce H.264.
pub fn parse_h264_encoders(listing: &str) -> Vec<String> {
    listing
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let flags = parts.next()?;
            let name = parts.next()?;
            let rest: String = parts.collect::<Vec<_>>().join(" ");
            (flags.starts_with('V') && flags.len() == 6 && rest.contains("(codec h264)"))
                .then(|| name.to_string())
        })
        .collect()
}

/// The preferred encoder among `available`.
pub fn choose_h264(available: &[String]) -> Option<String> {
    H264_PREFERENCE
        .iter()
        .find(|wanted| available.iter().any(|name| name == *wanted))
        .map(|name| name.to_string())
}

/// What the probe found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegInfo {
    pub available: bool,
    pub path: Option<String>,
    pub encoder: Option<String>,
    pub version: Option<String>,
    /// Why H.264 is not available, when it is not.
    pub reason: Option<String>,
    pub source: &'static str,
    /// The probe failed for a reason that may go away (timeout): not cached.
    #[serde(skip)]
    pub transient: bool,
}
impl FfmpegInfo {
    fn missing(reason: impl Into<String>, source: &'static str) -> Self {
        Self {
            available: false,
            path: None,
            encoder: None,
            version: None,
            reason: Some(reason.into()),
            source,
            transient: false,
        }
    }
}

/// Why a probe run failed.
#[derive(Debug)]
enum ProbeError {
    Timeout(String),
    Failed(String),
}

/// Runs `program args` with a timeout and returns its stdout.
fn run_probe(program: &Path, args: &[&str], timeout: Duration) -> Result<String, ProbeError> {
    let started = Instant::now();
    let mut child = loop {
        let spawned = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(child) => break child,
            // A freshly written binary stays "busy" while any process forked
            // in that window still holds its write handle; it clears quickly.
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && started.elapsed() < SPAWN_BUSY_RETRY =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                return Err(ProbeError::Failed(format!(
                    "cannot run {}: {error}",
                    program.display()
                )));
            }
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ProbeError::Timeout(format!(
                    "{} did not answer in time ({} s)",
                    program.display(),
                    timeout.as_secs_f32()
                )));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => return Err(ProbeError::Failed(error.to_string())),
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|error| ProbeError::Failed(error.to_string()))?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Probe the given environment (uncached).
pub fn probe(env_ffmpeg: Option<&OsStr>, path_var: Option<&OsStr>) -> FfmpegInfo {
    probe_with_timeout(env_ffmpeg, path_var, PROBE_TIMEOUT)
}

/// [`probe`] with an explicit per-run timeout.
pub fn probe_with_timeout(
    env_ffmpeg: Option<&OsStr>,
    path_var: Option<&OsStr>,
    timeout: Duration,
) -> FfmpegInfo {
    let (path, source) = match env_ffmpeg.filter(|value| !value.is_empty()) {
        Some(value) => {
            let path = PathBuf::from(value);
            if !path.is_absolute() || !is_executable(&path) {
                return FfmpegInfo::missing(
                    format!("{ENV_FFMPEG} must be an absolute path to an executable"),
                    "env",
                );
            }
            (path, "env")
        }
        None => match find_in_path("ffmpeg", path_var, &is_executable) {
            Some(path) => (path, "path"),
            None => {
                return FfmpegInfo::missing(
                    "ffmpeg was not found in PATH (install it or set NAUTAZ_FFMPEG)",
                    "path",
                );
            }
        },
    };
    let encoders = match run_probe(&path, &["-hide_banner", "-encoders"], timeout) {
        Ok(listing) => parse_h264_encoders(&listing),
        Err(error) => {
            let (reason, transient) = match error {
                ProbeError::Timeout(reason) => (reason, true),
                ProbeError::Failed(reason) => (reason, false),
            };
            let mut info = FfmpegInfo::missing(reason, source);
            info.path = Some(path.display().to_string());
            info.transient = transient;
            return info;
        }
    };
    let version = run_probe(&path, &["-hide_banner", "-version"], timeout)
        .ok()
        .and_then(|text| text.lines().next().map(str::to_string));
    let encoder = choose_h264(&encoders);
    FfmpegInfo {
        available: encoder.is_some(),
        path: Some(path.display().to_string()),
        reason: encoder.is_none().then(|| {
            format!(
                "ffmpeg has no supported H.264 encoder (wanted one of {})",
                H264_PREFERENCE.join(", ")
            )
        }),
        encoder,
        version,
        source,
        transient: false,
    }
}

/// Caches a definitive probe result; transient failures (timeouts) are probed again.
#[derive(Default)]
pub struct DetectCache(Mutex<Option<FfmpegInfo>>);
impl DetectCache {
    pub fn get_or_probe(&self, probe: impl FnOnce() -> FfmpegInfo) -> FfmpegInfo {
        let mut slot = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(info) = slot.as_ref() {
            return info.clone();
        }
        let info = probe();
        if !info.transient {
            *slot = Some(info.clone());
        }
        info
    }
}

static DETECTED: std::sync::LazyLock<DetectCache> = std::sync::LazyLock::new(DetectCache::default);

/// This process's ffmpeg (cached once the probe gives a definitive answer).
pub fn detect() -> FfmpegInfo {
    DETECTED.get_or_probe(|| {
        probe(
            std::env::var_os(ENV_FFMPEG).as_deref(),
            std::env::var_os("PATH").as_deref(),
        )
    })
}

/// Encoder-specific options (rate control and speed).
fn encoder_options(encoder: &str, bitrate: u64) -> Vec<String> {
    let rate = bitrate.to_string();
    match encoder {
        "libx264" => vec!["-preset".into(), "veryfast".into(), "-b:v".into(), rate],
        "h264_nvenc" => vec!["-preset".into(), "p4".into(), "-b:v".into(), rate],
        _ => vec!["-b:v".into(), rate],
    }
}

/// argv (after the program) that reads raw I420 frames at a constant `fps` from stdin
/// and writes an MP4 with the moov at the front. `limit_bytes` is ffmpeg's own output
/// cap (`-fs`).
pub fn h264_args(
    encoder: &str,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u64,
    limit_bytes: u64,
    output: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "yuv420p",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-video_size",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push(format!("{width}x{height}").into());
    args.push("-framerate".into());
    args.push(fps.to_string().into());
    args.extend(["-i", "pipe:0", "-an", "-c:v"].map(OsString::from));
    args.push(encoder.into());
    args.extend(
        encoder_options(encoder, bitrate)
            .into_iter()
            .map(OsString::from),
    );
    args.extend(
        [
            "-pix_fmt",
            "yuv420p",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-movflags",
            "+faststart",
            "-fs",
        ]
        .map(OsString::from),
    );
    args.push(limit_bytes.to_string().into());
    args.extend(["-f", "mp4", "-y"].map(OsString::from));
    args.push(output.as_os_str().to_os_string());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = "Encoders:
 V..... = Video
 ------
 V..... libx264              libx264 H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10 (codec h264)
 V..... libx264rgb           libx264 H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10 RGB (codec h264)
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder (codec h264)
 V....D h264_vaapi           H.264/AVC (VAAPI) (codec h264)
 V..... libvpx-vp9           libvpx VP9 (codec vp9)
 A..... aac                  AAC (Advanced Audio Coding)
";

    #[test]
    fn s019_parse_and_choose_h264_encoder() {
        let encoders = parse_h264_encoders(LISTING);
        assert_eq!(
            encoders,
            ["libx264", "libx264rgb", "h264_nvenc", "h264_vaapi"]
        );
        assert_eq!(choose_h264(&encoders).as_deref(), Some("libx264"));
        let with_openh264 = vec!["h264_nvenc".to_string(), "libopenh264".to_string()];
        assert_eq!(choose_h264(&with_openh264).as_deref(), Some("libopenh264"));
        assert_eq!(choose_h264(&["h264_vaapi".to_string()]), None);
        assert!(parse_h264_encoders("garbage\n\n").is_empty());
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s019_find_in_path_skips_relative_entries() {
        let exists = |path: &Path| path == Path::new("/usr/bin/ffmpeg");
        let path = OsString::from("relative:/opt/none:/usr/bin");
        assert_eq!(
            find_in_path("ffmpeg", Some(&path), &exists),
            Some(PathBuf::from("/usr/bin/ffmpeg"))
        );
        assert_eq!(
            find_in_path("ffmpeg", Some(OsStr::new("/opt")), &exists),
            None
        );
        assert_eq!(find_in_path("ffmpeg", None, &exists), None);
    }

    #[test]
    fn s019_probe_reports_missing_ffmpeg_with_a_reason() {
        let info = probe(None, Some(OsStr::new("/nonexistent-dir")));
        assert!(!info.available);
        assert!(info.reason.unwrap().contains("not found"));
        let relative = probe(Some(OsStr::new("ffmpeg")), None);
        assert!(!relative.available && relative.source == "env");
    }

    #[cfg(unix)]
    fn fake_ffmpeg(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("ffmpeg");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn s019_slow_probe_is_transient_and_not_cached() {
        let dir = std::env::temp_dir().join(format!("nautaz-ffmpeg-slow-{}", std::process::id()));
        let slow = fake_ffmpeg(&dir, "sleep 2");
        let info = probe_with_timeout(Some(slow.as_os_str()), None, Duration::from_millis(200));
        assert!(!info.available);
        assert!(info.transient, "a timeout must be marked transient");
        assert!(info.reason.unwrap().contains("did not answer in time"));

        let cache = DetectCache::default();
        let mut calls = 0;
        let first = cache.get_or_probe(|| {
            calls += 1;
            FfmpegInfo {
                transient: true,
                ..FfmpegInfo::missing("slow", "path")
            }
        });
        assert!(!first.available);
        let second = cache.get_or_probe(|| {
            calls += 1;
            FfmpegInfo {
                available: true,
                encoder: Some("libx264".into()),
                ..FfmpegInfo::missing("", "path")
            }
        });
        assert!(second.available, "a transient failure must be probed again");
        let third = cache.get_or_probe(|| {
            calls += 1;
            FfmpegInfo::missing("unused", "path")
        });
        assert!(third.available, "a definitive result is cached");
        assert_eq!(calls, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A just-written binary can be briefly "busy" (ETXTBSY) while another
    // thread forks with its write handle inherited: the probe must retry.
    #[cfg(target_os = "linux")]
    #[test]
    fn s019_probe_retries_a_briefly_busy_executable() {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("nautaz-ffmpeg-busy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ffmpeg");
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o755)
            .open(&path)
            .unwrap();
        writer.write_all(b"#!/bin/sh\necho ok\n").unwrap();
        writer.flush().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(writer);
        });
        let out = run_probe(&path, &[], Duration::from_secs(10));
        release.join().unwrap();
        assert_eq!(out.expect("a busy executable is retried").trim(), "ok");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn s019_probe_within_timeout_finds_the_encoder() {
        let dir = std::env::temp_dir().join(format!("nautaz-ffmpeg-ok-{}", std::process::id()));
        let listing = LISTING.replace('\n', "\\n");
        let ok = fake_ffmpeg(&dir, &format!("printf '{listing}'"));
        let info = probe_with_timeout(Some(ok.as_os_str()), None, Duration::from_secs(10));
        assert!(info.available && !info.transient);
        assert_eq!(info.encoder.as_deref(), Some("libx264"));
        assert!(
            PROBE_TIMEOUT >= Duration::from_secs(20),
            "loaded machines need a generous probe timeout"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s019_h264_args_are_an_argv_without_shell() {
        let args = h264_args(
            "libx264",
            1280,
            800,
            10,
            2_048_000,
            1_000_000,
            Path::new("/v/a b.mp4"),
        );
        let text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let joined = text.join(" ");
        assert!(joined.contains("-f rawvideo -pix_fmt yuv420p"));
        assert!(joined.contains("-video_size 1280x800 -framerate 10 -i pipe:0"));
        assert!(joined.contains("-c:v libx264 -preset veryfast"));
        assert!(joined.contains("-movflags +faststart -fs 1000000 -f mp4 -y"));
        // The output path is one argument, spaces included.
        assert_eq!(text.last().unwrap(), "/v/a b.mp4");
        let openh264 = h264_args("libopenh264", 2, 2, 1, 5, 6, Path::new("/o.mp4"));
        assert!(openh264.iter().any(|a| a == "libopenh264"));
        assert!(!openh264.iter().any(|a| a == "-preset"));
    }
}
