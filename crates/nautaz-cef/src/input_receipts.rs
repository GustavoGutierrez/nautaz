//! Spec 058 (C4): the page side of input receipts.
//!
//! Every main-world context gets one native capture listener on `window` when it is created
//! (before any page script, like `renderer_errors`), so no page handler can hide an event
//! from it. It tells the browser which trusted pointer/key events reached the document;
//! `nautaz_runtime::input_receipt` decides from that whether a click was received. The
//! message leaves the renderer while the event is being dispatched, so it survives a click
//! that navigates, closes the page or opens a dialog. The listener is a native function:
//! page scripts cannot read, call or remove it, and it never changes the event.

use cef::{
    Browser, CefString, Frame, ImplBrowser, ImplFrame, ImplListValue, ImplProcessMessage,
    ImplV8Context, ImplV8Handler, ImplV8Value, ProcessId, ProcessMessage, V8Context, V8Handler,
    V8Value, WrapV8Handler, process_message_create, rc::Rc as _, v8_context_get_current_context,
    v8_value_create_bool, v8_value_create_function, v8_value_create_string, wrap_v8_handler,
};
use std::cell::RefCell;

/// Renderer -> browser: the type of one trusted input event that reached a document.
pub(crate) const RECEIPT_MESSAGE: &str = "nautaz.input";
/// Browser -> renderer: make sure the frame is listening (sent before a click).
const LISTEN_MESSAGE: &str = "nautaz.input.listen";
const EVENTS: [&str; 4] = ["pointerdown", "pointerup", "pointercancel", "keyup"];

struct Listener {
    context: V8Context,
    add: V8Value,
    listener: V8Value,
}

thread_local! {
    /// Renderer main thread: the listener of each live context and the `addEventListener` it
    /// had before any page script. Adding the same function again with it is a no-op, so
    /// `listen` can run before every click; a page's own version (zone.js) would wrap the
    /// listener and add it twice.
    static LISTENERS: RefCell<Vec<Listener>> = const { RefCell::new(Vec::new()) };
}

wrap_v8_handler! {
    struct InputListener;
    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            arguments: Option<&[Option<V8Value>]>,
            _retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> ::std::os::raw::c_int {
            // `isTrusted` cannot be redefined: a page cannot fake a receipt.
            if let Some(Some(event)) = arguments.and_then(|a| a.first())
                && let Some(trusted) = event.value_bykey(Some(&CefString::from("isTrusted")))
                && trusted.is_bool() != 0
                && trusted.bool_value() != 0
                && let Some(kind) = event.value_bykey(Some(&CefString::from("type")))
                && kind.is_string() != 0
                && let Some(frame) = v8_context_get_current_context().and_then(|c| c.frame())
                && let Some(mut message) =
                    process_message_create(Some(&CefString::from(RECEIPT_MESSAGE)))
                && let Some(arguments) = message.argument_list()
            {
                arguments.set_size(1);
                arguments.set_string(0, Some(&CefString::from(&kind.string_value())));
                frame.send_process_message(ProcessId::BROWSER, Some(&mut message));
            }
            1
        }
    }
}

/// Renderer process: a frame got a new context (first load, navigation).
pub(crate) fn context_created(context: &mut V8Context) {
    listen(context);
}

/// Renderer process: drop the listener of a context that goes away.
pub(crate) fn context_released(context: Option<&mut V8Context>) {
    if let Some(context) = context {
        LISTENERS.with(|all| {
            all.borrow_mut()
                .retain(|known| known.context.is_same(Some(context)) == 0)
        });
    }
}

/// Renderer process: `document.open()` removes every listener of the window, and a frame
/// without scripts has no context until somebody asks for it. Returns 1 when handled.
pub(crate) fn receive_listen(
    frame: Option<&mut Frame>,
    message: Option<&mut ProcessMessage>,
) -> ::std::os::raw::c_int {
    let (Some(frame), Some(message)) = (frame, message) else {
        return 0;
    };
    if CefString::from(&message.name()).to_string() != LISTEN_MESSAGE {
        return 0;
    }
    if let Some(mut context) = frame.v8_context() {
        listen(&mut context);
    }
    1
}

fn listen(context: &mut V8Context) {
    if context.enter() == 0 {
        return;
    }
    if let Some(mut global) = context.global()
        && let Some((add, listener)) = listener_of(context, &global)
    {
        for event in EVENTS {
            add.execute_function(
                Some(&mut global),
                Some(&[
                    v8_value_create_string(Some(&CefString::from(event))),
                    Some(listener.clone()),
                    v8_value_create_bool(1),
                ]),
            );
        }
    }
    context.exit();
}

/// `(addEventListener, listener)` of an entered context, made the first time.
fn listener_of(context: &mut V8Context, global: &V8Value) -> Option<(V8Value, V8Value)> {
    let known = LISTENERS.with(|all| {
        all.borrow()
            .iter()
            .find(|known| known.context.is_same(Some(context)) != 0)
            .map(|known| (known.add.clone(), known.listener.clone()))
    });
    known.or_else(|| {
        let add = global
            .value_bykey(Some(&CefString::from("addEventListener")))
            .filter(|add| add.is_function() != 0)?;
        let mut handler = InputListener::new();
        let listener =
            v8_value_create_function(Some(&CefString::from("nautazInput")), Some(&mut handler))?;
        LISTENERS.with(|all| {
            all.borrow_mut().push(Listener {
                context: context.clone(),
                add: add.clone(),
                listener: listener.clone(),
            })
        });
        Some((add, listener))
    })
}

/// Browser process: ask every frame of the page to listen. Sent before the probe that
/// resolves the target, on the same channel, so the frame listens before the click leaves.
pub(crate) fn request(browser: &Browser) {
    for identifier in crate::memory::frame_identifiers(browser) {
        if let Some(frame) =
            browser.frame_by_identifier(Some(&CefString::from(identifier.as_str())))
            && let Some(mut message) =
                process_message_create(Some(&CefString::from(LISTEN_MESSAGE)))
        {
            frame.send_process_message(ProcessId::RENDERER, Some(&mut message));
        }
    }
}

/// Browser process: the event type of a receipt, `None` for any other message.
pub(crate) fn receipt(message: &ProcessMessage) -> Option<String> {
    (CefString::from(&message.name()).to_string() == RECEIPT_MESSAGE).then(|| {
        message
            .argument_list()
            .map(|arguments| CefString::from(&arguments.string(0)).to_string())
            .unwrap_or_default()
    })
}
