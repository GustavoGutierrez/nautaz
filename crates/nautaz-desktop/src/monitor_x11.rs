//! Spec 013: X11 side of the monitor choice, through `x11rb` (pure-Rust
//! connection, the same crate version winit already links).
//!
//! - Monitors come from RandR 1.5 `GetMonitors` (what `xrandr --listmonitors`
//!   prints) before eframe creates its event loop.
//! - `Xft.dpi` from `RESOURCE_MANAGER` gives the scale winit will use.
//! - `_NET_WM_USER_TIME = 0` on the still unmapped window tells the window
//!   manager (EWMH) not to activate it when it is mapped: no focus stealing.
use crate::monitor::{MonitorInfo, scale_from_resources};
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

fn connect() -> Result<(RustConnection, u32), String> {
    let (conn, screen) = RustConnection::connect(None).map_err(|e| format!("X11 connect: {e}"))?;
    let root = conn.setup().roots[screen].root;
    Ok((conn, root))
}

/// Active monitors (RandR 1.5) and the `Xft.dpi` scale.
pub fn detect() -> Result<(Vec<MonitorInfo>, f64), String> {
    let (conn, root) = connect()?;
    let err = |e: &dyn std::fmt::Display| format!("RandR: {e}");
    let version = conn
        .randr_query_version(1, 5)
        .map_err(|e| err(&e))?
        .reply()
        .map_err(|e| err(&e))?;
    if (version.major_version, version.minor_version) < (1, 5) {
        return Err(format!(
            "RandR {}.{} has no GetMonitors (needs 1.5)",
            version.major_version, version.minor_version
        ));
    }
    let reply = conn
        .randr_get_monitors(root, true)
        .map_err(|e| err(&e))?
        .reply()
        .map_err(|e| err(&e))?;
    let mut monitors = Vec::with_capacity(reply.monitors.len());
    for info in reply.monitors {
        let name = conn
            .get_atom_name(info.name)
            .map_err(|e| err(&e))?
            .reply()
            .map_err(|e| err(&e))?;
        monitors.push(MonitorInfo {
            name: String::from_utf8_lossy(&name.name).into_owned(),
            x: info.x.into(),
            y: info.y.into(),
            width: info.width.into(),
            height: info.height.into(),
            primary: info.primary,
        });
    }
    let resources = conn
        .get_property(
            false,
            root,
            AtomEnum::RESOURCE_MANAGER,
            AtomEnum::STRING,
            0,
            1 << 16,
        )
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| String::from_utf8_lossy(&reply.value).into_owned())
        .unwrap_or_default();
    Ok((monitors, scale_from_resources(&resources)))
}

/// Marks `window` as "not activated by the user" before it is mapped.
pub fn suppress_activation(window: u32) -> Result<(), String> {
    let (conn, _) = connect()?;
    let atom = conn
        .intern_atom(false, b"_NET_WM_USER_TIME")
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?
        .atom;
    conn.change_property32(PropMode::REPLACE, window, atom, AtomEnum::CARDINAL, &[0])
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| e.to_string())?;
    conn.flush().map_err(|e| e.to_string())
}
