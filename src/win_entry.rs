//! Spec 028: entry points of the Windows `nautaz.dll`, loaded by CEF's bootstrap executables
//! (CEF >= 138 has no `cef_sandbox.lib`; see `include/cef_sandbox_win.h`):
//!
//! - `nautaz.exe` = `bootstrap.exe` (GUI subsystem) calls `RunWinMain`;
//! - `nautaz-cli.exe` = `bootstrapc.exe` (console subsystem) calls `RunConsoleMain`.
//!
//! The bootstrap loads the DLL with its own file name (`nautaz.exe` -> `nautaz.dll`), hence
//! the package ships the same DLL twice (`packaging/windows/build.sh`). Both entries store the
//! sandbox info for `execute_process`/`initialize`, run the shared entry and end the process
//! with `ExitProcess` (after `CefShutdown` the sandbox broker can otherwise hang on return).
//! Spec 034: from here the same engine as Linux runs (window, serve, --service).

use std::ffi::{c_char, c_int, c_void};

/// Leading fields of `cef_version_info_t` (`include/cef_version_info.h`); only these are read.
#[repr(C)]
pub struct CefVersionInfo {
    size: usize,
    cef_version_major: c_int,
    cef_version_minor: c_int,
    cef_version_patch: c_int,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> c_int;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
}

const MB_ICONERROR: u32 = 0x10;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The window build has no console: fatal errors also go to a message box.
fn message_box(message: &str) {
    let text = wide(message);
    let caption = wide("Nautaz Browser");
    // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_ICONERROR,
        );
    }
}

/// `None` when the bootstrap's libcef matches the CEF this DLL was built against.
fn version_mismatch(info: *const CefVersionInfo) -> Option<String> {
    if info.is_null() {
        return None;
    }
    // SAFETY: the bootstrap passes a valid `cef_version_info_t` whose `size` covers the
    // fields read here (checked before reading them).
    let info = unsafe { &*info };
    if info.size < std::mem::size_of::<CefVersionInfo>() {
        return Some("CEF_VERSION_MISMATCH: unexpected cef_version_info_t size".into());
    }
    let found = (
        info.cef_version_major,
        info.cef_version_minor,
        info.cef_version_patch,
    );
    let expected = nautaz_cef::CEF_VERSION;
    (found != expected).then(|| {
        format!(
            "CEF_VERSION_MISMATCH: libcef {}.{}.{} next to the executable, built for {}.{}.{}",
            found.0, found.1, found.2, expected.0, expected.1, expected.2
        )
    })
}

fn run(sandbox_info: *mut c_void, version_info: *const CefVersionInfo) -> ! {
    let code = match version_mismatch(version_info) {
        Some(error) => {
            eprintln!("{error}");
            if let Some(sink) = crate::entry::error_sink() {
                sink(&error);
            }
            1
        }
        None => {
            nautaz_cef::set_sandbox_info(sandbox_info);
            crate::entry::run()
        }
    };
    // SAFETY: ends the process; nothing runs after it.
    unsafe { ExitProcess(code as u32) }
}

/// Called by `nautaz.exe` (CEF `bootstrap.exe`, GUI subsystem).
///
/// # Safety
/// Only CEF's bootstrap calls it, with the pointers described in `cef_sandbox_win.h`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn RunWinMain(
    _instance: *mut c_void,
    _command_line: *const u16,
    _show: c_int,
    sandbox_info: *mut c_void,
    version_info: *const CefVersionInfo,
) -> c_int {
    crate::entry::set_error_sink(message_box);
    run(sandbox_info, version_info)
}

/// Called by `nautaz-cli.exe` (CEF `bootstrapc.exe`, console subsystem). Arguments are read
/// from the process command line (`std::env::args`), as on Linux.
///
/// # Safety
/// Only CEF's bootstrap calls it, with the pointers described in `cef_sandbox_win.h`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn RunConsoleMain(
    _argc: c_int,
    _argv: *mut *mut c_char,
    sandbox_info: *mut c_void,
    version_info: *const CefVersionInfo,
) -> c_int {
    run(sandbox_info, version_info)
}
