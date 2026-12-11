//! Spec 051 (E01): uncaught exceptions with their stack, without a DevTools session.
//!
//! `Runtime.enable` on the page's DevTools session reports `Runtime.exceptionThrown`, but
//! keeping that domain enabled for the life of a space delays the first paint of every
//! cross-process navigation (measured: FCP +300–550 ms on about half the loads), which would
//! distort the lab metrics this spec builds on. CEF's renderer hook needs nothing enabled:
//! with `uncaught_exception_stack_size` set, V8 captures the stack of an uncaught exception
//! and `OnUncaughtException` hands it to the renderer process handler, which forwards it to
//! the browser as a process message shaped like CDP's `exceptionDetails` (the browser side
//! reuses `nautaz_protocol::exception_from_cdp`).
//!
//! Unhandled rejections never reach that hook, so each main-world context gets a native
//! `unhandledrejection` listener when it is created (before any page script runs); it reads
//! the reason's `stack` text (`nautaz_protocol::rejection_details`). The listener is a
//! native function: page scripts cannot read it, and it never calls `preventDefault`.

use cef::{
    CefString, Frame, ImplFrame, ImplListValue, ImplProcessMessage, ImplV8Context, ImplV8Exception,
    ImplV8Handler, ImplV8StackFrame, ImplV8StackTrace, ImplV8Value, ProcessId, V8Context,
    V8Exception, V8Handler, V8StackTrace, V8Value, WrapV8Handler, process_message_create,
    rc::Rc as _, v8_context_get_current_context, v8_value_create_function, v8_value_create_string,
    wrap_v8_handler,
};
use nautaz_protocol::{MAX_STACK_FRAMES, rejection_details};
use serde_json::{Value, json};

/// Name of the renderer → browser process message.
pub(crate) const EXCEPTION_MESSAGE: &str = "nautaz.exception";
/// Frames V8 captures for an uncaught exception (`Settings::uncaught_exception_stack_size`).
pub(crate) const UNCAUGHT_STACK_SIZE: i32 = MAX_STACK_FRAMES as i32;

/// Renderer process: forward one uncaught exception to the browser.
pub(crate) fn forward_uncaught_exception(
    frame: Option<&mut Frame>,
    exception: Option<&mut V8Exception>,
    stack_trace: Option<&mut V8StackTrace>,
) {
    let (Some(frame), Some(exception)) = (frame, exception) else {
        return;
    };
    send(frame, &exception_details(exception, stack_trace.as_deref()));
}

/// Largest rejection `stack` text read (V8 caps frames; this bounds long messages).
const MAX_REJECTION_TEXT: usize = 16 * 1024;

wrap_v8_handler! {
    struct RejectionListener;
    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            arguments: Option<&[Option<V8Value>]>,
            _retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> ::std::os::raw::c_int {
            if let Some(Some(event)) = arguments.and_then(|a| a.first())
                && let Some(text) = rejection_text(event)
                && let Some(mut frame) = v8_context_get_current_context().and_then(|c| c.frame())
            {
                send(&mut frame, &rejection_details(&text));
            }
            1
        }
    }
}

/// The reason of an `unhandledrejection` event as text: an `Error`'s `stack` (or its
/// `message`), or a string reason.
fn rejection_text(event: &V8Value) -> Option<String> {
    let key = |name: &str| CefString::from(name);
    let reason = event.value_bykey(Some(&key("reason")))?;
    let text = if reason.is_string() != 0 {
        CefString::from(&reason.string_value()).to_string()
    } else if reason.is_object() != 0 {
        let field = |name: &str| {
            reason
                .value_bykey(Some(&key(name)))
                .filter(|value| value.is_string() != 0)
                .map(|value| CefString::from(&value.string_value()).to_string())
        };
        field("stack").or_else(|| field("message"))?
    } else {
        return None;
    };
    let mut end = text.len().min(MAX_REJECTION_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some(text[..end].to_string())
}

/// Renderer process: listen to the unhandled rejections of a new main-world context.
pub(crate) fn watch_rejections(context: Option<&mut V8Context>) {
    let Some(context) = context else {
        return;
    };
    if context.enter() == 0 {
        return;
    }
    if let Some(mut global) = context.global()
        && let Some(add) = global.value_bykey(Some(&CefString::from("addEventListener")))
        && add.is_function() != 0
    {
        let mut handler = RejectionListener::new();
        let listener = v8_value_create_function(
            Some(&CefString::from("nautazRejection")),
            Some(&mut handler),
        );
        let kind = v8_value_create_string(Some(&CefString::from("unhandledrejection")));
        if listener.is_some() && kind.is_some() {
            add.execute_function(Some(&mut global), Some(&[kind, listener]));
        }
    }
    context.exit();
}

fn send(frame: &mut Frame, details: &Value) {
    let Some(mut message) = process_message_create(Some(&CefString::from(EXCEPTION_MESSAGE)))
    else {
        return;
    };
    let Some(arguments) = message.argument_list() else {
        return;
    };
    arguments.set_size(1);
    arguments.set_string(0, Some(&CefString::from(details.to_string().as_str())));
    frame.send_process_message(ProcessId::BROWSER, Some(&mut message));
}

/// The CDP `exceptionDetails` shape (0-based lines and columns) of a V8 exception.
fn exception_details(exception: &V8Exception, stack_trace: Option<&V8StackTrace>) -> Value {
    let message = CefString::from(&exception.message()).to_string();
    // V8 prefixes the message of an uncaught exception; the console text carries it too.
    let description = message
        .strip_prefix("Uncaught ")
        .unwrap_or(&message)
        .to_string();
    let mut frames = Vec::new();
    if let Some(trace) = stack_trace.filter(|trace| trace.is_valid() != 0) {
        for index in 0..trace.frame_count().min(UNCAUGHT_STACK_SIZE) {
            let Some(frame) = trace.frame(index) else {
                continue;
            };
            frames.push(json!({
                "functionName": CefString::from(&frame.function_name()).to_string(),
                "url": CefString::from(&frame.script_name_or_source_url()).to_string(),
                "lineNumber": (frame.line_number() - 1).max(0),
                "columnNumber": (frame.column() - 1).max(0),
            }));
        }
    }
    json!({
        "text": "Uncaught",
        "url": CefString::from(&exception.script_resource_name()).to_string(),
        "lineNumber": (exception.line_number() - 1).max(0),
        "columnNumber": exception.start_column().max(0),
        "exception": {"description": description},
        "stackTrace": {"callFrames": frames},
    })
}
