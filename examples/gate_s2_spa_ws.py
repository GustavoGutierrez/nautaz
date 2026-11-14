#!/usr/bin/env python3
"""Gate: SPA routing (pushState) and an active WebSocket that must not break waits.

SPA: a client-side router changes the route with history.pushState and renders the
new view after a delay. `wait url` and `wait text` must see it; `status.url` must
follow the pushed URL; `back` must return to the previous route (popstate).
WebSocket: a local stdlib WebSocket server pushes a frame every 100 ms; the page
updates the DOM on each frame. `wait` (load/text/selector), `act` (frameFresh and
condition) and `snapshot` must keep working while the socket is open, and the page
must answer an echo round-trip.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_spa_ws.py $PWD/target/debug/nautaz
"""
import base64
import hashlib
import socketserver
import struct
import threading
import time

from gate_common import Daemon, Fixture, find_node, run_gate, wait_until

SPA = """<!doctype html><meta charset="utf-8"><title>SPA home</title>
<nav><a href="/app/list" id="go-list">List</a> <a href="/app/detail" id="go-detail">Detail</a></nav>
<main id="view">Home view</main>
<script>
const report = (t, v) => fetch('/report?tag=' + t + '&value=' + encodeURIComponent(v));
const render = (path) => {
  const view = document.getElementById('view');
  view.textContent = 'Loading…';
  setTimeout(() => {
    if (path === '/app/list') { view.innerHTML = '<ul><li>Uno</li><li>Dos</li></ul><p>List ready</p>'; document.title = 'SPA list'; }
    else if (path === '/app/detail') { view.innerHTML = '<h2>Detail ready</h2>'; document.title = 'SPA detail'; }
    else { view.textContent = 'Home view'; document.title = 'SPA home'; }
    report('render', path);
  }, 600);
};
document.addEventListener('click', e => {
  const a = e.target.closest('a'); if (!a) return;
  e.preventDefault(); history.pushState({}, '', a.getAttribute('href')); render(location.pathname);
});
window.addEventListener('popstate', () => { report('popstate', location.pathname); render(location.pathname); });
</script>"""

WS_PAGE = """<!doctype html><meta charset="utf-8"><title>WS</title>
<p id="count">0</p><p id="echo">none</p><button id="b" onclick="document.getElementById('clicked').textContent='Clicked ok'">Press</button><p id="clicked"></p>
<script>
const report = (t, v) => fetch('/report?tag=' + t + '&value=' + encodeURIComponent(v));
const ws = new WebSocket('ws://127.0.0.1:__WSPORT__/feed');
let n = 0;
ws.onopen = () => { report('ws', 'open'); ws.send('ping-from-page'); };
ws.onmessage = (m) => {
  if (m.data.startsWith('echo:')) { document.getElementById('echo').textContent = m.data; report('ws', m.data); return; }
  n++; document.getElementById('count').textContent = String(n);
  if (n === 30) { const p = document.createElement('p'); p.id = 'thirty'; p.textContent = 'Thirty frames'; document.body.appendChild(p); }
};
ws.onclose = () => report('ws', 'closed');
ws.onerror = () => report('ws', 'error');
</script>"""


class WsHandler(socketserver.BaseRequestHandler):
    """Minimal RFC 6455 server: handshake, server pushes every 100 ms, echoes client text."""

    def handle(self):
        data = b""
        while b"\r\n\r\n" not in data:
            chunk = self.request.recv(4096)
            if not chunk:
                return
            data += chunk
        headers = {}
        for line in data.decode("latin-1").split("\r\n")[1:]:
            if ":" in line:
                key, value = line.split(":", 1)
                headers[key.strip().lower()] = value.strip()
        accept = base64.b64encode(
            hashlib.sha1((headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
        ).decode()
        self.request.sendall(
            ("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
             f"Sec-WebSocket-Accept: {accept}\r\n\r\n").encode()
        )
        self.server.connections += 1
        lock = threading.Lock()
        stop = threading.Event()

        def send(text):
            payload = text.encode()
            header = bytes([0x81, len(payload)]) if len(payload) < 126 else bytes([0x81, 126]) + struct.pack(">H", len(payload))
            with lock:
                self.request.sendall(header + payload)

        def pusher():
            i = 0
            while not stop.is_set():
                i += 1
                try:
                    send(f"tick {i}")
                except OSError:
                    return
                self.server.frames_sent += 1
                time.sleep(0.1)

        threading.Thread(target=pusher, daemon=True).start()
        try:
            while True:
                head = self._recv(2)
                if not head:
                    break
                opcode, length = head[0] & 0x0F, head[1] & 0x7F
                if length == 126:
                    length = struct.unpack(">H", self._recv(2))[0]
                elif length == 127:
                    length = struct.unpack(">Q", self._recv(8))[0]
                mask = self._recv(4)
                payload = bytes(b ^ mask[i % 4] for i, b in enumerate(self._recv(length)))
                if opcode == 0x8:
                    break
                if opcode == 0x1:
                    send("echo:" + payload.decode())
        finally:
            stop.set()

    def _recv(self, n):
        buf = b""
        while len(buf) < n:
            chunk = self.request.recv(n - len(buf))
            if not chunk:
                return b""
            buf += chunk
        return buf


def body(session, r):
    ws = socketserver.ThreadingTCPServer(("127.0.0.1", 0), WsHandler)
    ws.daemon_threads = True
    ws.connections = 0
    ws.frames_sent = 0
    threading.Thread(target=ws.serve_forever, daemon=True).start()
    ws_page = WS_PAGE.replace("__WSPORT__", str(ws.server_address[1]))
    repaint = ("<!doctype html><title>Repaint</title><p id=c>0</p><p id=still>static</p>"
               "<script>let i=0;setInterval(()=>{document.getElementById('c').textContent=String(++i)},100)</script>")
    static = "<!doctype html><title>Static</title><p>static</p><input aria-label=x>"
    fx = Fixture({"/repaint": repaint, "/static": static, "/app": SPA, "/app/": SPA, "/app/list": SPA, "/app/detail": SPA, "/ws": ws_page})
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    space = d.create_space(800, 600)
    try:
        # ---- SPA
        start = d.goto(space, fx.base + "/app")
        snap = d.call("snapshot", {"space": space})
        link = find_node(snap, path="a#go-list")
        d.call("click", {"space": space, "ref": link["ref"], "revision": snap["revision"]})
        url_wait = d.try_call("wait", {"space": space, "condition": {"kind": "url", "url": "/app/list", "mode": "contains"}, "timeoutMs": 3000})
        r.check("SPA: wait url sees the pushState route", url_wait[0] and url_wait[1]["matched"] is True, url_wait)
        text_wait = d.try_call("wait", {"space": space, "condition": {"kind": "text", "text": "List ready"}, "timeoutMs": 4000})
        r.check("SPA: wait text sees the view rendered after the route change", text_wait[0] and text_wait[1]["matched"], text_wait)
        status = d.status(space)
        r.check("SPA: status.url follows pushState", status["url"] == fx.base + "/app/list", status["url"])
        r.check("SPA: status.title follows document.title", status["title"] == "SPA list", status["title"])
        r.check("SPA: no document load for pushState (single document request)",
                len(fx.hits("/app/list")) == 0, len(fx.hits("/app/list")))
        print(f"info: navigationId before={start['navigationId']} after pushState={status['navigationId']}")
        r.check("SPA: pushState is reflected in navigation state (navigationId or events)",
                status["navigationId"] > start["navigationId"]
                or any("/app/list" in (e.get("url") or "") for e in status.get("navigationEvents", [])),
                {"navigationId": [start["navigationId"], status["navigationId"]], "events": status.get("navigationEvents", [])[-3:]})
        snap = d.call("snapshot", {"space": space})
        r.check("SPA: snapshot after route change has the new view",
                any((n.get("name") or "") == "Uno" for n in snap["nodes"]), [n.get("name") for n in snap["nodes"]][:12])
        detail = find_node(snap, path="a#go-detail")
        acted = d.try_call("act", {"space": space, "action": {"kind": "click", "ref": detail["ref"], "revision": snap["revision"]},
                                   "wait": {"kind": "text", "text": "Detail ready"}, "timeoutMs": 5000})
        r.check("SPA: act click + wait text across a route change", acted[0] and acted[1]["wait"]["matched"], acted)
        status = d.status(space)
        r.check("SPA: canGoBack after two pushes", status.get("canGoBack") is True, status.get("canGoBack"))
        back = d.try_call("back", {"space": space})
        r.check("SPA: back accepted", back[0], back)
        back_wait = d.try_call("wait", {"space": space, "condition": {"kind": "text", "text": "List ready"}, "timeoutMs": 4000})
        r.check("SPA: back fires popstate and the previous view renders",
                back_wait[0] and back_wait[1]["matched"] and "/app/list" in fx.events("popstate"),
                {"wait": back_wait, "popstate": fx.events("popstate")})
        status = d.status(space)
        r.check("SPA: status.url after back is the previous route", status["url"] == fx.base + "/app/list", status["url"])

        # ---- active WebSocket
        d.goto(space, fx.base + "/ws")
        opened = wait_until(lambda: "open" in fx.events("ws"), 8)
        r.check("WS: socket opened", bool(opened) and ws.connections >= 1, fx.events("ws"))
        load = d.try_call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 3000})
        r.check("WS: wait load matches with an open socket", load[0] and load[1]["matched"], load)
        thirty = d.try_call("wait", {"space": space, "condition": {"kind": "text", "text": "Thirty frames"}, "timeoutMs": 10000})
        r.check("WS: wait text on content driven by WS frames", thirty[0] and thirty[1]["matched"], thirty)
        selector = d.try_call("wait", {"space": space, "condition": {"kind": "selector", "selector": "#thirty"}, "timeoutMs": 2000})
        r.check("WS: wait selector with continuous WS traffic", selector[0] and selector[1]["matched"], selector)
        echo = wait_until(lambda: "echo:ping-from-page" in fx.events("ws"), 5)
        r.check("WS: echo round-trip", bool(echo), fx.events("ws"))
        t0 = time.monotonic()
        snap = d.try_call("snapshot", {"space": space})
        r.check("WS: snapshot works during traffic", snap[0] and snap[1]["count"] > 0, snap if not snap[0] else "")
        print(f"info: snapshot under WS traffic took {time.monotonic() - t0:.2f}s")
        fresh = d.try_call("act", {"space": space, "action": {"kind": "press", "key": "Tab"}, "timeoutMs": 4000})
        r.check("WS: act without wait (frameFresh) completes", fresh[0] and fresh[1]["wait"]["kind"] == "frameFresh", fresh)
        snap = d.call("snapshot", {"space": space, "role": "button"})
        btn = find_node(snap, path="button#b")
        clicked = d.try_call("act", {"space": space, "action": {"kind": "click", "ref": btn["ref"]},
                                     "wait": {"kind": "text", "text": "Clicked ok"}, "timeoutMs": 4000})
        if clicked[0]:
            r.check("WS: act click by ref + wait text under traffic", clicked[1]["wait"]["matched"], clicked)
        else:
            r.check("WS: act click by ref + wait text under traffic (STALE expected only from registry invalidation)",
                    clicked[1].get("code") == "STALE_REFERENCE", clicked)
            print("info: ref invalidated by the WS-driven DOM update between snapshot and act")
            coord = d.try_call("act", {"space": space, "action": {"kind": "click", "x": btn["rect"]["x"] + 5, "y": btn["rect"]["y"] + 5},
                                       "wait": {"kind": "text", "text": "Clicked ok"}, "timeoutMs": 4000})
            r.check("WS: act click by point + wait text under traffic", coord[0] and coord[1]["wait"]["matched"], coord)
        if not fresh[0]:
            print(f"info: act frameFresh error under WS: {fresh[1]}")
        timeout = d.try_call("wait", {"space": space, "condition": {"kind": "text", "text": "never-there"}, "timeoutMs": 800})
        r.check("WS: wait still times out cleanly (WAIT_TIMEOUT, not hang)",
                not timeout[0] and timeout[1].get("code") == "WAIT_TIMEOUT", timeout)
        print(f"info: WS frames sent {ws.frames_sent}")

        # Root-cause controls for the frameFresh result: static page vs. repaint without WS.
        d.goto(space, fx.base + "/static")
        ctl = d.try_call("act", {"space": space, "action": {"kind": "press", "key": "Tab"}, "timeoutMs": 4000})
        r.check("control: act frameFresh on a static page completes", ctl[0] and ctl[1]["wait"]["kind"] == "frameFresh", ctl)
        d.goto(space, fx.base + "/repaint")
        rp = d.try_call("act", {"space": space, "action": {"kind": "press", "key": "Tab"}, "timeoutMs": 4000})
        r.check("control: act frameFresh on a page repainting every 100 ms (no WS) completes",
                rp[0] and rp[1]["wait"]["kind"] == "frameFresh", rp)
        rp_wait = d.try_call("act", {"space": space, "action": {"kind": "press", "key": "Tab"},
                                     "wait": {"kind": "selector", "selector": "#still"}, "timeoutMs": 4000})
        r.check("control: act with an explicit wait on a repainting page completes", rp_wait[0] and rp_wait[1]["wait"]["matched"], rp_wait)
    finally:
        d.shutdown()
        fx.close()
        ws.shutdown()
        ws.server_close()


if __name__ == "__main__":
    run_gate("spa-websocket", body)
