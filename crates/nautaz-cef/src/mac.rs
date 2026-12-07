//! Spec 034, macOS: what the CEF host needs before any CEF call.
//!
//! - The framework is not linked: [`load_framework`] loads it with `cef::library_loader` from
//!   `Contents/Frameworks` (main app) or three levels up (helper apps), for the whole process.
//! - Helpers (`Nautaz Helper*.app`, same binary) initialize the macOS sandbox before
//!   `execute_process` ([`init_helper_sandbox`]).
//! - Chromium calls `-[NSApp isHandlingSendEvent]`/`setHandlingSendEvent:` and expects the
//!   application object to conform to `CrAppControlProtocol`. Instead of a custom
//!   `NSApplication` subclass (which would clash with winit's own principal class), the two
//!   methods and the protocols are added to `NSApplication` itself, so every subclass has them
//!   ([`prepare_application`]).

use cef::args::Args;
use objc2::ffi;
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, Imp, Sel};
use objc2::{msg_send, sel};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// `true` for the helper executables inside `Contents/Frameworks/*.app`.
pub(crate) fn is_helper(exe: &Path) -> bool {
    exe.to_string_lossy().contains(".app/Contents/Frameworks/")
}

/// Loads the Chromium Embedded Framework for the rest of the process. Helpers start the
/// macOS sandbox first, as CEF requires (before the framework is loaded).
pub(crate) fn load_framework() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| format!("current_exe: {error}"))?;
    let helper = is_helper(&exe);
    if helper {
        init_helper_sandbox(&Args::new());
    }
    let loader = cef::library_loader::LibraryLoader::new(&exe, helper);
    if !loader.load() {
        return Err(format!(
            "CEF_FRAMEWORK_MISSING: cannot load the Chromium Embedded Framework next to {}",
            exe.display()
        ));
    }
    // Unloading would invalidate every CEF symbol: the framework stays until exit.
    std::mem::forget(loader);
    Ok(())
}

/// Helper processes only: the macOS sandbox, kept for the life of the process.
fn init_helper_sandbox(args: &Args) {
    let mut sandbox = cef::sandbox::Sandbox::new();
    sandbox.initialize(args.as_main_args());
    std::mem::forget(sandbox);
}

static HANDLING_SEND_EVENT: AtomicBool = AtomicBool::new(false);

extern "C-unwind" fn is_handling_send_event(_this: *mut AnyObject, _cmd: Sel) -> Bool {
    Bool::new(HANDLING_SEND_EVENT.load(Ordering::Relaxed))
}

extern "C-unwind" fn set_handling_send_event(_this: *mut AnyObject, _cmd: Sel, value: Bool) {
    HANDLING_SEND_EVENT.store(value.as_bool(), Ordering::Relaxed);
}

// Objective-C type encodings: BOOL is `B` on arm64 and `c` on x86_64.
#[cfg(target_arch = "aarch64")]
const GETTER_TYPES: &std::ffi::CStr = c"B@:";
#[cfg(target_arch = "aarch64")]
const SETTER_TYPES: &std::ffi::CStr = c"v@:B";
#[cfg(not(target_arch = "aarch64"))]
const GETTER_TYPES: &std::ffi::CStr = c"c@:";
#[cfg(not(target_arch = "aarch64"))]
const SETTER_TYPES: &std::ffi::CStr = c"v@:c";

/// Adds the `CrAppControlProtocol` methods (and the protocols the framework registered) to
/// `NSApplication`. With `create`, also creates the shared application (services without a
/// window); the desktop window lets winit create it with its own subclass.
pub(crate) fn prepare_application(create: bool) -> Result<(), String> {
    let class = AnyClass::get(c"NSApplication").ok_or("NSApplication class not found")?;
    let raw = class as *const AnyClass as *mut AnyClass;
    // SAFETY: the implementations match the selectors' signatures and type encodings;
    // `class_addMethod` keeps an existing implementation (it only adds missing methods).
    unsafe {
        let getter: extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool = is_handling_send_event;
        let setter: extern "C-unwind" fn(*mut AnyObject, Sel, Bool) = set_handling_send_event;
        ffi::class_addMethod(
            raw,
            sel!(isHandlingSendEvent),
            std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool, Imp>(getter),
            GETTER_TYPES.as_ptr(),
        );
        ffi::class_addMethod(
            raw,
            sel!(setHandlingSendEvent:),
            std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel, Bool), Imp>(setter),
            SETTER_TYPES.as_ptr(),
        );
        for name in [c"CrAppProtocol", c"CrAppControlProtocol", c"CefAppProtocol"] {
            if let Some(protocol) = AnyProtocol::get(name) {
                ffi::class_addProtocol(raw, protocol);
            }
        }
        if create {
            let _: *mut AnyObject = msg_send![class, sharedApplication];
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s034_helpers_are_the_apps_inside_frameworks() {
        assert!(is_helper(Path::new(
            "/Applications/Nautaz.app/Contents/Frameworks/Nautaz Helper (Renderer).app/Contents/MacOS/Nautaz Helper (Renderer)"
        )));
        assert!(!is_helper(Path::new(
            "/Applications/Nautaz.app/Contents/MacOS/Nautaz"
        )));
    }
}
