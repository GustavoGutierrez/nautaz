"""Local HTTP server for the public benchmark corpus (`bench/corpus/`).

Binds 127.0.0.1 on a FIXED port (default 8765) so URLs, and therefore the exact bytes
that enter a model's context, are identical across runs and machines. Stdlib only.

Routes:
- static files under `bench/corpus/` (`/x/` serves `/x/index.html`);
- `/app` and `/app/*` serve `app.html` (SPA deep links);
- `/miniwob/miniwob/<task>.html` serves the vendored MiniWoB++ task with
  `<script src="/miniwob-bench.js">` injected before `</body>` (seed, timer, reward beacon);
- `GET /report?tag=..&value=..` records a page-side outcome (204);
- `POST /login`, `POST /wizard/submit`, `POST /frame/check` validate the form server-side,
  record the outcome and redirect (303).

Outcomes are read out of band by the success checks; they never enter the measured context.
"""
import http.server
import mimetypes
import pathlib
import threading
import urllib.parse

CORPUS = pathlib.Path(__file__).resolve().parent / "corpus"

# Synthetic credentials (public, fake). Never real secrets.
LOGIN_EMAIL = "agente@example.test"
LOGIN_SECRET = "Nz-BENCH-FAKE-SECRET-42"
FRAME_CODE = "7Q-ALFA"
WIZARD_EXPECTED = {"name": "Ada", "country": "pt", "terms": "on"}

mimetypes.add_type("text/javascript", ".mjs")
MINIWOB_BOOTSTRAP = b'<script src="/miniwob-bench.js"></script>\n'


class CorpusServer:
    def __init__(self, port=8765):
        self.reports = []
        self.requests = []
        self.lock = threading.Lock()
        server = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def do_GET(self):
                parsed = urllib.parse.urlsplit(self.path)
                query = dict(urllib.parse.parse_qsl(parsed.query, keep_blank_values=True))
                server._log(parsed.path, "GET")
                if parsed.path == "/report":
                    server.record(query.get("tag", ""), query.get("value", ""))
                    return self._send(204, "text/plain", b"")
                path = parsed.path
                if path == "/app" or path.startswith("/app/"):
                    path = "/app.html"
                elif path == "/login":
                    path = "/login.html"
                elif path == "/welcome":
                    path = "/welcome.html"
                elif path == "/table":
                    path = "/table.html"
                elif path == "/consent":
                    path = "/consent.html"
                elif path == "/long":
                    path = "/long.html"
                if path.endswith("/"):
                    path += "index.html"
                if path == "/favicon.ico":
                    return self._send(204, "image/x-icon", b"")
                file = (CORPUS / path.lstrip("/")).resolve()
                if CORPUS not in file.parents or not file.is_file():
                    return self._send(404, "text/plain", b"not found")
                ctype = mimetypes.guess_type(file.name)[0] or "application/octet-stream"
                if ctype.startswith("text/") or ctype.endswith("json"):
                    ctype += "; charset=utf-8"
                body = file.read_bytes()
                if path.startswith("/miniwob/miniwob/") and path.endswith(".html"):
                    # vendored file unchanged on disk; only the bench bootstrap is injected
                    body = body.replace(b"</body>", MINIWOB_BOOTSTRAP + b"</body>", 1)
                self._send(200, ctype, body)

            def do_POST(self):
                parsed = urllib.parse.urlsplit(self.path)
                server._log(parsed.path, "POST")
                length = int(self.headers.get("Content-Length") or 0)
                form = dict(urllib.parse.parse_qsl(self.rfile.read(length).decode(), keep_blank_values=True))
                if parsed.path == "/login":
                    ok = form.get("email") == LOGIN_EMAIL and form.get("password") == LOGIN_SECRET
                    server.record("login", "ok" if ok else "bad")
                    return self._redirect("/welcome" if ok else "/login?error=1")
                if parsed.path == "/wizard/submit":
                    ok = all(form.get(k) == v for k, v in WIZARD_EXPECTED.items())
                    server.record("wizard", "ok" if ok else "bad:" + urllib.parse.urlencode(form))
                    return self._redirect("/wizard/done.html" if ok else "/wizard/")
                if parsed.path == "/frame/check":
                    ok = form.get("code") == FRAME_CODE
                    server.record("frame", "ok" if ok else "bad")
                    return self._redirect("/frame/ok.html" if ok else "/frame/inner.html")
                self._send(404, "text/plain", b"not found")

            def _redirect(self, location):
                self.send_response(303)
                self.send_header("Location", location)
                self.send_header("Content-Length", "0")
                self.end_headers()

            def _send(self, status, ctype, body):
                self.send_response(status)
                self.send_header("Content-Type", ctype)
                self.send_header("Cache-Control", "no-store")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_):
                pass

        self.httpd = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
        self.port = self.httpd.server_port
        self.base = f"http://127.0.0.1:{self.port}"
        threading.Thread(target=self.httpd.serve_forever, daemon=True).start()

    def _log(self, path, method):
        with self.lock:
            self.requests.append((method, path))

    def record(self, tag, value):
        with self.lock:
            self.reports.append((tag, value))

    def reset(self):
        with self.lock:
            self.reports.clear()
            self.requests.clear()

    def events(self, tag):
        with self.lock:
            return [v for t, v in self.reports if t == tag]

    def close(self):
        self.httpd.shutdown()
        self.httpd.server_close()
