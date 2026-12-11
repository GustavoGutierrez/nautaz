#!/usr/bin/env python3
"""A stand-in `org.freedesktop.Notifications` server for E2E tests (spec 053, H08).

Owns the name on the session bus given by DBUS_SESSION_BUS_ADDRESS (a private
`dbus-daemon` started by the test, never the user's own bus) and appends one JSON line per
`Notify` call to the log file given as the only argument. Answers `GetCapabilities` and
`GetServerInformation` like a minimal server. Stops on SIGTERM.

Usage: DBUS_SESSION_BUS_ADDRESS=... python3 examples/fake_notifications.py LOG
"""
import json
import signal
import sys

from gi.repository import Gio, GLib

XML = """
<node>
  <interface name="org.freedesktop.Notifications">
    <method name="Notify">
      <arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/>
      <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/>
      <arg type="a{sv}" direction="in"/><arg type="i" direction="in"/>
      <arg type="u" direction="out"/>
    </method>
    <method name="GetCapabilities"><arg type="as" direction="out"/></method>
    <method name="GetServerInformation">
      <arg type="s" direction="out"/><arg type="s" direction="out"/>
      <arg type="s" direction="out"/><arg type="s" direction="out"/>
    </method>
    <method name="CloseNotification"><arg type="u" direction="in"/></method>
  </interface>
</node>
"""


def main():
    log = open(sys.argv[1], "a", buffering=1)
    info = Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0]
    counter = {"n": 0}

    def call(_conn, _sender, _path, _iface, method, params, invocation):
        if method == "Notify":
            app, replaces, icon, summary, body, actions, hints, timeout = params.unpack()
            counter["n"] += 1
            log.write(json.dumps({"app": app, "icon": icon, "summary": summary, "body": body,
                                  "actions": actions, "hints": {k: str(v) for k, v in hints.items()},
                                  "timeout": timeout, "id": counter["n"]}) + "\n")
            invocation.return_value(GLib.Variant("(u)", (counter["n"],)))
        elif method == "GetCapabilities":
            invocation.return_value(GLib.Variant("(as)", (["body"],)))
        elif method == "GetServerInformation":
            invocation.return_value(GLib.Variant("(ssss)", ("fake", "nautaz-e2e", "1", "1.2")))
        else:
            invocation.return_value(None)

    def acquired(conn, _name):
        conn.register_object("/org/freedesktop/Notifications", info, call, None, None)

    def ready(_conn, _name):
        print("ready", flush=True)

    Gio.bus_own_name(Gio.BusType.SESSION, "org.freedesktop.Notifications",
                     Gio.BusNameOwnerFlags.NONE, acquired, ready, None)
    loop = GLib.MainLoop()
    GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGTERM, loop.quit)
    loop.run()


if __name__ == "__main__":
    main()
