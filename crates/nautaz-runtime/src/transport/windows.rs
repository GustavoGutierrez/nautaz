//! Windows named pipe transport (`\\.\pipe\nautaz-<user>`).
//!
//! - The pipe is created with a protected DACL that grants access only to the
//!   current user SID (owner set to that SID) and `PIPE_REJECT_REMOTE_CLIENTS`.
//! - The first instance uses `FILE_FLAG_FIRST_PIPE_INSTANCE`; if the name is
//!   already taken the daemon fails with `SOCKET_BUSY`. Pipes leave no residue
//!   on disk, so there is no `SOCKET_STALE` state on Windows.
//! - All I/O is overlapped so accept can be polled and reads/writes honor timeouts.
//! - Clients connect with identification-only impersonation and verify that the
//!   pipe owner is the current user before sending a request.
//!
//! Compile-checked only from Linux; no runtime evidence on Windows yet.

use super::endpoint::{classify_pipe_create_error, pipe_flags, pipe_sddl, validate_pipe_name};
use super::{Connection, Listener};
use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FlushFileBuffers,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_UNLIMITED_INSTANCES, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};

// The pure flag table in `endpoint` must match the real Win32 values.
const _: () = {
    assert!(pipe_flags::PIPE_ACCESS_DUPLEX == PIPE_ACCESS_DUPLEX);
    assert!(pipe_flags::FILE_FLAG_OVERLAPPED == FILE_FLAG_OVERLAPPED);
    assert!(pipe_flags::FILE_FLAG_FIRST_PIPE_INSTANCE == FILE_FLAG_FIRST_PIPE_INSTANCE);
    assert!(pipe_flags::PIPE_REJECT_REMOTE_CLIENTS == PIPE_REJECT_REMOTE_CLIENTS);
    assert!(pipe_flags::SECURITY_SQOS_PRESENT == SECURITY_SQOS_PRESENT);
    assert!(pipe_flags::SECURITY_IDENTIFICATION == SECURITY_IDENTIFICATION);
    assert!(pipe_flags::ERROR_PIPE_BUSY == ERROR_PIPE_BUSY);
};

const PIPE_BUFFER_BYTES: u32 = 64 * 1024;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> u32 {
    // SAFETY: no preconditions.
    unsafe { GetLastError() }
}

fn os_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

fn timeout_ms(timeout: Option<Duration>) -> u32 {
    match timeout {
        None => INFINITE,
        Some(value) => value.as_millis().min(u128::from(INFINITE - 1)) as u32,
    }
}

/// Owned Win32 handle; null/INVALID are treated as empty.
struct Handle(HANDLE);

// SAFETY: kernel handles may be used and closed from any thread.
unsafe impl Send for Handle {}

impl Handle {
    fn take(&mut self) -> Handle {
        Handle(std::mem::replace(&mut self.0, null_mut()))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: we own the handle and close it exactly once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn manual_reset_event() -> io::Result<Handle> {
    // SAFETY: plain unnamed manual-reset event.
    let event = unsafe { CreateEventW(null(), 1, 0, null()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(event))
}

/// `TOKEN_USER` buffer of the current process (8-byte aligned).
struct UserSid(Vec<u64>);

impl UserSid {
    fn current() -> io::Result<Self> {
        let mut token = null_mut();
        // SAFETY: valid out pointer; pseudo-handle from GetCurrentProcess.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = Handle(token);
        let mut len = 0u32;
        // SAFETY: size query with a null buffer is the documented pattern.
        unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut len) };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
        // SAFETY: the buffer holds at least `len` bytes.
        if unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                len,
                &mut len,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(buffer))
    }

    fn psid(&self) -> PSID {
        // SAFETY: the buffer was filled by GetTokenInformation(TokenUser).
        unsafe { (*(self.0.as_ptr() as *const TOKEN_USER)).User.Sid }
    }

    fn to_sddl_string(&self) -> io::Result<String> {
        let mut raw: *mut u16 = null_mut();
        // SAFETY: valid SID; the out string is freed with LocalFree.
        if unsafe { ConvertSidToStringSidW(self.psid(), &mut raw) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0usize;
        // SAFETY: NUL-terminated string allocated by the system.
        while unsafe { *raw.add(len) } != 0 {
            len += 1;
        }
        let value = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(raw, len) });
        unsafe { LocalFree(raw as HLOCAL) };
        Ok(value)
    }
}

struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is immutable after creation and only read by the kernel.
unsafe impl Send for SecurityDescriptor {}

impl SecurityDescriptor {
    fn current_user_only() -> Result<Self, String> {
        let sid = UserSid::current()
            .and_then(|sid| sid.to_sddl_string())
            .map_err(|error| format!("SOCKET_ERROR: current user SID: {error}"))?;
        let sddl = pipe_sddl(&sid).map_err(|error| error.to_string())?;
        let sddl = wide(&sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: valid NUL-terminated SDDL; the descriptor is freed in Drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(format!(
                "SOCKET_ERROR: pipe security descriptor: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(Self(descriptor))
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
            unsafe { LocalFree(self.0 as HLOCAL) };
        }
    }
}

/// One server pipe instance waiting for (or holding) a client.
struct Instance {
    pipe: Handle,
    event: Handle,
    overlapped: Box<OVERLAPPED>,
    pending: bool,
    connected: bool,
}

// SAFETY: the OVERLAPPED block is heap-pinned and owned by this instance.
unsafe impl Send for Instance {}

impl Instance {
    fn create(name: &[u16], descriptor: &SecurityDescriptor, first: bool) -> Result<Self, u32> {
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        // SAFETY: valid name/attributes; the handle is owned by `Handle`.
        let pipe = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                pipe_flags::open_mode(first),
                pipe_flags::pipe_mode(),
                PIPE_UNLIMITED_INSTANCES,
                PIPE_BUFFER_BYTES,
                PIPE_BUFFER_BYTES,
                0,
                &attributes,
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            return Err(last_error());
        }
        let pipe = Handle(pipe);
        let event =
            manual_reset_event().map_err(|error| error.raw_os_error().unwrap_or(0) as u32)?;
        // SAFETY: OVERLAPPED is plain data; all-zero is its documented initial state.
        let mut overlapped: Box<OVERLAPPED> = Box::new(unsafe { std::mem::zeroed() });
        overlapped.hEvent = event.0;
        let mut instance = Self {
            pipe,
            event,
            overlapped,
            pending: false,
            connected: false,
        };
        instance
            .start_connect()
            .map_err(|error| error.raw_os_error().unwrap_or(0) as u32)?;
        Ok(instance)
    }

    fn start_connect(&mut self) -> io::Result<()> {
        // SAFETY: the OVERLAPPED block outlives the operation (cancelled in Drop).
        if unsafe { ConnectNamedPipe(self.pipe.0, &mut *self.overlapped) } != 0 {
            self.connected = true;
            return Ok(());
        }
        match last_error() {
            ERROR_IO_PENDING => self.pending = true,
            ERROR_PIPE_CONNECTED => self.connected = true,
            code => return Err(os_error(code)),
        }
        Ok(())
    }

    fn poll(&mut self) -> io::Result<bool> {
        if self.connected {
            return Ok(true);
        }
        // SAFETY: valid event handle.
        match unsafe { WaitForSingleObject(self.event.0, 0) } {
            WAIT_TIMEOUT => Ok(false),
            WAIT_OBJECT_0 => {
                let mut transferred = 0u32;
                // SAFETY: the operation has completed; this only reads its status.
                let ok = unsafe {
                    GetOverlappedResult(self.pipe.0, &*self.overlapped, &mut transferred, 0)
                };
                self.pending = false;
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                self.connected = true;
                Ok(true)
            }
            _ => Err(io::Error::last_os_error()),
        }
    }

    fn into_stream(mut self) -> PipeStream {
        PipeStream {
            pipe: self.pipe.take(),
            event: self.event.take(),
            read_timeout: None,
            write_timeout: None,
            server: true,
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if self.pending && !self.pipe.0.is_null() {
            let mut transferred = 0u32;
            // SAFETY: cancel the pending connect and wait so the kernel stops
            // referencing the OVERLAPPED block before it is freed.
            unsafe {
                CancelIoEx(self.pipe.0, &*self.overlapped);
                GetOverlappedResult(self.pipe.0, &*self.overlapped, &mut transferred, 1);
            }
        }
    }
}

/// Endpoint guard. Removes nothing: a named pipe disappears with its last handle.
pub struct SocketFile {
    _endpoint: String,
}

pub struct PipeListener {
    name: Vec<u16>,
    display: String,
    descriptor: SecurityDescriptor,
    next: Instance,
}

pub fn bind(path: &Path) -> Result<(PipeListener, SocketFile), String> {
    let display = path.to_string_lossy().into_owned();
    validate_pipe_name(&display).map_err(|error| error.to_string())?;
    let descriptor = SecurityDescriptor::current_user_only()?;
    let name = wide(&display);
    // Probe first (like the Unix connect probe): any existing instance, even one
    // whose ACL denies us, means the name is taken. FILE_FLAG_FIRST_PIPE_INSTANCE
    // below still closes the race between this probe and the create.
    // SAFETY: valid NUL-terminated name; a successful probe handle is closed at once.
    let probe = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            pipe_flags::client_flags(),
            null_mut(),
        )
    };
    let probe_error = if probe == INVALID_HANDLE_VALUE {
        last_error()
    } else {
        drop(Handle(probe));
        ERROR_PIPE_BUSY
    };
    if probe_error != pipe_flags::ERROR_FILE_NOT_FOUND {
        let kind = classify_pipe_create_error(probe_error);
        if kind == "SOCKET_BUSY" {
            return Err(format!(
                "SOCKET_BUSY: {display} is already served by another daemon or process"
            ));
        }
    }
    let display_for_guard = display.clone();
    let next = Instance::create(&name, &descriptor, true).map_err(|code| {
        let kind = classify_pipe_create_error(code);
        let detail = if kind == "SOCKET_BUSY" {
            "is already served by another daemon or process"
        } else {
            "could not be created"
        };
        format!("{kind}: {display} {detail} ({})", os_error(code))
    })?;
    Ok((
        PipeListener {
            name,
            display,
            descriptor,
            next,
        },
        SocketFile {
            _endpoint: display_for_guard,
        },
    ))
}

impl Listener for PipeListener {
    type Conn = PipeStream;

    fn poll_accept(&mut self) -> io::Result<Option<PipeStream>> {
        if !self.next.poll()? {
            return Ok(None);
        }
        // Keep one listening instance alive at all times so the name stays ours.
        let replacement =
            Instance::create(&self.name, &self.descriptor, false).map_err(os_error)?;
        let connected = std::mem::replace(&mut self.next, replacement);
        Ok(Some(connected.into_stream()))
    }

    fn endpoint(&self) -> String {
        self.display.clone()
    }
}

pub struct PipeStream {
    pipe: Handle,
    event: Handle,
    read_timeout: Option<Duration>,
    write_timeout: Option<Duration>,
    server: bool,
}

// SAFETY: handles are owned; operations take `&mut self`.
unsafe impl Send for PipeStream {}

enum Op<'a> {
    Read(&'a mut [u8]),
    Write(&'a [u8]),
}

impl PipeStream {
    fn overlapped_io(&mut self, op: Op<'_>, timeout: Option<Duration>) -> io::Result<usize> {
        // SAFETY: zeroed OVERLAPPED is the documented initial state.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = self.event.0;
        // SAFETY: buffers and OVERLAPPED stay alive until the operation completes
        // or is cancelled and drained below.
        let ok = unsafe {
            match op {
                Op::Read(buffer) => ReadFile(
                    self.pipe.0,
                    buffer.as_mut_ptr(),
                    buffer.len().min(u32::MAX as usize) as u32,
                    null_mut(),
                    &mut overlapped,
                ),
                Op::Write(buffer) => WriteFile(
                    self.pipe.0,
                    buffer.as_ptr(),
                    buffer.len().min(u32::MAX as usize) as u32,
                    null_mut(),
                    &mut overlapped,
                ),
            }
        };
        if ok == 0 {
            let code = last_error();
            if code != ERROR_IO_PENDING {
                return Err(os_error(code));
            }
            // SAFETY: valid event handle.
            let wait = unsafe { WaitForSingleObject(self.event.0, timeout_ms(timeout)) };
            if wait != WAIT_OBJECT_0 {
                let mut transferred = 0u32;
                // SAFETY: cancel and drain so the stack OVERLAPPED is released.
                let completed = unsafe {
                    CancelIoEx(self.pipe.0, &overlapped);
                    GetOverlappedResult(self.pipe.0, &overlapped, &mut transferred, 1)
                };
                if completed != 0 {
                    return Ok(transferred as usize);
                }
                return Err(if wait == WAIT_TIMEOUT {
                    io::Error::new(io::ErrorKind::TimedOut, "named pipe operation timed out")
                } else {
                    io::Error::last_os_error()
                });
            }
        }
        let mut transferred = 0u32;
        // SAFETY: the operation completed; read its result.
        if unsafe { GetOverlappedResult(self.pipe.0, &overlapped, &mut transferred, 1) } == 0 {
            return Err(os_error(last_error()));
        }
        Ok(transferred as usize)
    }
}

impl io::Read for PipeStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let timeout = self.read_timeout;
        match self.overlapped_io(Op::Read(buffer), timeout) {
            Err(error)
                if matches!(
                    error.raw_os_error().map(|code| code as u32),
                    Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED)
                ) =>
            {
                Ok(0)
            }
            other => other,
        }
    }
}

impl io::Write for PipeStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let timeout = self.write_timeout;
        self.overlapped_io(Op::Write(buffer), timeout)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Connection for PipeStream {
    fn set_timeouts(&mut self, read: Option<Duration>, write: Option<Duration>) -> io::Result<()> {
        self.read_timeout = read;
        self.write_timeout = write;
        Ok(())
    }
}

impl Drop for PipeStream {
    fn drop(&mut self) {
        if self.server && !self.pipe.0.is_null() {
            // Let the client drain the response before the instance is torn down.
            // SAFETY: owned, connected server handle.
            unsafe {
                FlushFileBuffers(self.pipe.0);
                DisconnectNamedPipe(self.pipe.0);
            }
        }
    }
}

fn verify_server_owner(pipe: HANDLE) -> io::Result<()> {
    let mut owner: PSID = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: valid handle opened with GENERIC_READ (includes READ_CONTROL).
    let status = unsafe {
        GetSecurityInfo(
            pipe,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(os_error(status));
    }
    let me = UserSid::current();
    // SAFETY: both SIDs are valid while `descriptor`/`me` are alive.
    let same = me
        .as_ref()
        .map(|me| unsafe { EqualSid(owner, me.psid()) } != 0)
        .unwrap_or(false);
    unsafe { LocalFree(descriptor as HLOCAL) };
    me?;
    if !same {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "named pipe server is owned by another account",
        ));
    }
    Ok(())
}

/// Dial the daemon pipe, waiting up to `timeout` while all instances are busy.
pub fn connect(path: &Path, timeout: Duration) -> io::Result<PipeStream> {
    let display = path.to_string_lossy();
    validate_pipe_name(&display)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
    let name = wide(&display);
    let deadline = Instant::now() + timeout;
    let pipe = loop {
        // SAFETY: valid NUL-terminated name; handle owned below.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                pipe_flags::client_flags(),
                null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            break Handle(handle);
        }
        let code = last_error();
        let remaining = deadline.saturating_duration_since(Instant::now());
        if code != ERROR_PIPE_BUSY || remaining.is_zero() {
            return Err(os_error(code));
        }
        // SAFETY: valid name; waits for a free instance.
        unsafe { WaitNamedPipeW(name.as_ptr(), timeout_ms(Some(remaining)).max(1)) };
    };
    verify_server_owner(pipe.0)?;
    Ok(PipeStream {
        pipe,
        event: manual_reset_event()?,
        read_timeout: None,
        write_timeout: None,
        server: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipe(label: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(format!(r"\\.\pipe\nautaz-{label}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn second_bind_on_a_live_pipe_is_socket_busy() {
        let name = pipe("busy");
        let (_listener, _guard) = bind(&name).unwrap();
        let error = bind(&name).err().unwrap();
        assert!(error.starts_with("SOCKET_BUSY"), "{error}");
    }

    #[test]
    fn pipe_name_is_released_with_the_listener() {
        let name = pipe("release");
        let (listener, guard) = bind(&name).unwrap();
        drop(listener);
        drop(guard);
        assert!(bind(&name).is_ok(), "no stale state after shutdown");
    }

    #[test]
    fn missing_pipe_maps_to_socket_connect() {
        let error =
            super::super::exchange(&pipe("missing"), "{}", Duration::from_secs(1)).unwrap_err();
        assert_eq!(error.code, "SOCKET_CONNECT");
    }

    #[test]
    fn connect_rejects_non_pipe_paths() {
        let error = connect(Path::new(r"C:\Temp\nautaz.sock"), Duration::from_secs(1))
            .err()
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
