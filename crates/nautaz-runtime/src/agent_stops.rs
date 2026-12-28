//! Spec 058 (C6): `<config>/agent-stops.json`, the agents the person paused or revoked.
//!
//! Written on every change, atomically and 0600. The window and `serve` share the file, so
//! a change is applied to what is on disk under a lock, never to a copy read at startup;
//! members this version does not know are kept.
//!
//! A file that cannot be read never stops Nautaz and never gives access back: every
//! identified client starts paused (it can still read) until the person resumes it. The
//! damaged file is kept as `agent-stops.json.damaged`.

use crate::file_lock::FileLock;
use nautaz_protocol::{AgentStop, ConnectionState, SavedStops, StopSaver};
use serde_json::Value;
use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const STOPS_FILE: &str = "agent-stops.json";
const FORMAT: &str = "nautaz.agent-stops/v1";
/// Far above what 64 stops and 256 resumed agents take.
const MAX_BYTES: u64 = 256 * 1024;
const LOCK_WAIT: Duration = Duration::from_secs(1);

/// `<config>/agent-stops.json`, next to `artifacts.json` (same folder rules).
pub fn stops_path(get: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    crate::artifact_dirs::config_path(get).map(|path| path.with_file_name(STOPS_FILE))
}

/// The document as it is on disk, with the members this version does not know.
type Document = serde_json::Map<String, Value>;

/// The saved stops; `Err` = they cannot be known.
fn read(path: &Path) -> Result<(SavedStops, Document), String> {
    let mut bytes = Vec::new();
    match std::fs::File::open(path) {
        Ok(file) => file
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok((SavedStops::default(), Document::new()));
        }
        Err(error) => return Err(error.to_string()),
    };
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("larger than {MAX_BYTES} bytes"));
    }
    let document: Document = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if document.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(format!("its format is not {FORMAT}"));
    }
    let saved: SavedStops =
        serde_json::from_value(Value::Object(document.clone())).map_err(|e| e.to_string())?;
    if saved
        .stops
        .iter()
        .any(|s| s.state == ConnectionState::Active)
    {
        return Err("a stop is neither paused nor revoked".into());
    }
    Ok((saved, document))
}

fn write(path: &Path, saved: &SavedStops, mut document: Document) -> std::io::Result<()> {
    document.remove("holdAllExcept");
    if let Value::Object(members) = serde_json::to_value(saved)? {
        document.extend(members);
    }
    document.insert("format".into(), FORMAT.into());
    let tmp = path.with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = private(&tmp, true)?;
        file.write_all(&serde_json::to_vec_pretty(&document)?)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn private(path: &Path, new: bool) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).create_new(new);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// One process at a time changes the file.
fn lock(path: &Path) -> std::io::Result<FileLock> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let started = Instant::now();
    loop {
        if let Some(lock) = FileLock::try_new(private(&path.with_extension("lock"), false)?)? {
            return Ok(lock);
        }
        if started.elapsed() > LOCK_WAIT {
            return Err(std::io::Error::new(
                ErrorKind::WouldBlock,
                "another Nautaz is writing it",
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What is on disk now. A damaged file is set aside and replaced by one that holds every
/// agent, so the next start does not find it missing.
fn load(path: &Path) -> (SavedStops, Document) {
    match read(path) {
        Ok(found) => found,
        Err(error) => {
            let saved = SavedStops::hold();
            let kept = path.with_extension("json.damaged");
            let replaced =
                std::fs::copy(path, &kept).and_then(|_| write(path, &saved, Document::new()));
            tracing::warn!(
                file = %path.display(),
                %error,
                replaced = replaced.is_ok(),
                "the paused and revoked agents cannot be read: every agent starts paused until it is resumed"
            );
            (saved, Document::new())
        }
    }
}

fn change(path: &Path, key: &str, stop: Option<AgentStop>) -> Result<(), String> {
    let apply = || -> std::io::Result<()> {
        let _lock = lock(path)?;
        let (mut saved, document) = load(path);
        let before = saved.clone();
        for dropped in saved.apply(key, stop) {
            tracing::warn!(agent = %dropped.key(), "too many stopped agents: the oldest is forgotten");
        }
        if saved == before {
            return Ok(());
        }
        write(path, &saved, document)
    };
    apply().map_err(|error| {
        tracing::warn!(file = %path.display(), %error, "the state of an agent was not saved");
        error.to_string()
    })
}

/// The stops saved in `path` and what keeps the next changes there.
pub fn open(path: PathBuf) -> (SavedStops, StopSaver) {
    let saved = {
        // Without the lock it is still read: the writers replace the file whole.
        let _lock = path.exists().then(|| lock(&path));
        load(&path).0
    };
    let saver = StopSaver::new(move |key, stop| change(&path, key, stop));
    (saved, saver)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_protocol::Via;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("nautaz-stops-{}", uuid::Uuid::new_v4()));
            Self(dir)
        }
        fn file(&self) -> PathBuf {
            self.0.join(STOPS_FILE)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn stop(client: &str) -> AgentStop {
        AgentStop {
            id: "mcp-1".into(),
            via: Via::Mcp,
            client: client.into(),
            state: ConnectionState::Paused,
            changed_at: 5,
        }
    }

    #[test]
    fn c6_a_change_is_private_and_read_back_and_unknown_members_are_kept() {
        let dir = Dir::new();
        assert_eq!(open(dir.file()).0, SavedStops::default());
        assert!(!dir.file().exists());
        change(&dir.file(), "mcp/codex", Some(stop("codex"))).unwrap();
        let mut document = read(&dir.file()).unwrap().1;
        document.insert("later".into(), 7.into());
        std::fs::write(dir.file(), serde_json::to_vec(&document).unwrap()).unwrap();
        // Another Nautaz with the same folder stops another agent: neither is lost.
        change(&dir.file(), "mcp/cursor", Some(stop("cursor"))).unwrap();
        change(&dir.file(), "mcp/codex", None).unwrap();
        let (saved, document) = read(&dir.file()).unwrap();
        assert_eq!(saved.stops, [stop("cursor")]);
        assert_eq!(document["later"], 7);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.file()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn c6_a_damaged_file_holds_every_agent_now_and_at_the_next_start() {
        let huge = vec![b' '; MAX_BYTES as usize + 1];
        let cases: [&[u8]; 6] = [
            b"",
            b"{\"format\":\"nautaz.agent-stops/v1\",\"stops\":[{\"id\"",
            b"[]",
            b"{\"format\":\"nautaz.agent-stops/v2\",\"stops\":[]}",
            b"{\"format\":\"nautaz.agent-stops/v1\",\"stops\":[{\"id\":\"a\",\"via\":\"mcp\",\"client\":\"codex\",\"state\":\"active\",\"changedAt\":1}]}",
            &huge,
        ];
        for bytes in cases {
            let dir = Dir::new();
            std::fs::create_dir_all(&dir.0).unwrap();
            std::fs::write(dir.file(), bytes).unwrap();
            assert_eq!(open(dir.file()).0, SavedStops::hold());
            assert_eq!(open(dir.file()).0, SavedStops::hold(), "next start");
            let kept = std::fs::read(dir.0.join("agent-stops.json.damaged")).unwrap();
            assert_eq!(kept, bytes);
            change(&dir.file(), "mcp/codex", None).unwrap();
            let resumed = open(dir.file()).0.hold_all_except.unwrap();
            assert_eq!(resumed.into_iter().collect::<Vec<_>>(), ["mcp/codex"]);
        }
    }

    #[test]
    fn c6_a_folder_that_cannot_be_written_is_an_error_not_a_panic() {
        let dir = Dir::new();
        std::fs::write(&dir.0, b"a file where the folder goes").unwrap();
        assert!(change(&dir.file(), "mcp/codex", Some(stop("codex"))).is_err());
        std::fs::remove_file(&dir.0).unwrap();
    }
}
