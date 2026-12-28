//! Spec 058 (C1): a file lock that ends when its owner drops it.
//!
//! An advisory lock belongs to the open file, not to the descriptor: while a child process
//! is between `fork` and `exec` it holds a copy of every descriptor, so closing ours leaves
//! the folder locked (`PROFILE_BUSY`) until that child runs its program. Any thread that
//! starts a process (`ffmpeg`, an engine) opens that window. Unlocking explicitly releases
//! the lock for every copy.

use std::fs::{File, TryLockError};

/// An exclusive lock, released on drop.
#[derive(Debug)]
pub struct FileLock(File);

impl FileLock {
    /// Locks `file`; `Ok(None)` when another open file holds it.
    pub fn try_new(file: File) -> std::io::Result<Option<Self>> {
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    pub fn file(&mut self) -> &mut File {
        &mut self.0
    }
}

#[cfg(unix)]
impl std::os::fd::AsRawFd for FileLock {
    fn as_raw_fd(&self) -> std::os::fd::RawFd {
        self.0.as_raw_fd()
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// How long a program that was just written may stay busy (`ETXTBSY`) before giving up.
const BUSY_RETRY: std::time::Duration = std::time::Duration::from_secs(2);

/// Starts a program that may have just been written: it stays "busy" while any process
/// forked in that window still has a copy of its write handle, which clears quickly.
pub fn spawn_written(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    let started = std::time::Instant::now();
    loop {
        match command.spawn() {
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && started.elapsed() < BUSY_RETRY =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            spawned => return spawned,
        }
    }
}

/// A child process stopped between `fork` and `exec`, with a copy of every descriptor open
/// at that moment, until it is dropped.
#[cfg(all(test, unix))]
pub(crate) struct ForkedCopy {
    go: std::io::PipeWriter,
    child: Option<std::thread::JoinHandle<()>>,
}

#[cfg(all(test, unix))]
impl ForkedCopy {
    pub(crate) fn new() -> Self {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        let (mut ready, forked) = std::io::pipe().unwrap();
        let (wait, go) = std::io::pipe().unwrap();
        let child = std::thread::spawn(move || {
            let (forked, wait) = (&forked, &wait);
            let (forked, wait) = (forked.as_raw_fd(), wait.as_raw_fd());
            let mut command = std::process::Command::new("true");
            // SAFETY: only async-signal-safe calls on descriptors open in this closure's
            // thread, with a buffer on the child's stack.
            unsafe {
                command.pre_exec(move || {
                    let mut byte = [1u8];
                    libc::write(forked, byte.as_ptr().cast(), 1);
                    libc::read(wait, byte.as_mut_ptr().cast(), 1);
                    Ok(())
                })
            };
            command.status().unwrap();
        });
        ready.read_exact(&mut [0]).unwrap();
        Self {
            go,
            child: Some(child),
        }
    }
}

#[cfg(all(test, unix))]
impl Drop for ForkedCopy {
    fn drop(&mut self) {
        use std::io::Write;
        self.go.write_all(&[1]).unwrap();
        self.child.take().unwrap().join().unwrap();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn c1_a_dropped_lock_is_free_while_a_forked_child_still_has_the_file() {
        let path = std::env::temp_dir().join(format!("nautaz-lock-{}", uuid::Uuid::new_v4()));
        let open = || {
            File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
                .unwrap()
        };
        let lock = FileLock::try_new(open()).unwrap().expect("free");
        assert!(FileLock::try_new(open()).unwrap().is_none(), "held");
        let child = ForkedCopy::new();
        drop(lock);
        let again = FileLock::try_new(open()).unwrap();
        drop(child);
        std::fs::remove_file(&path).unwrap();
        assert!(again.is_some(), "still locked by the child's copy");
    }
}
