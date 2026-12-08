#!/usr/bin/env python3
"""Local fixture app for the Nautaz CI example (spec 044-B E05).

A tiny shop with a sign-in, a cart and a checkout, served on 127.0.0.1 only. It stands in for
your staging site: point `STAGING_URL` at the real one instead. `/healthz` answers 200 once the
app is ready (the readiness wait polls it); `READY_DELAY` seconds delay that on purpose so the
wait is exercised. The checkout never confirms the order: `known-failure.feature` fails on it
on purpose.

Spec 044-C: `/diag?variant=base|change` is the diagnostics fixture — a render-blocking slow
script (`/asset/slow.js?ms=N`, 300 ms in `base`, 900 ms in `change`), an image from another
origin without `Timing-Allow-Origin` (`http://localhost:<port>/pixel.png`, so the browser hides
its network phases: the expected partial case), an input without a label (an `audit` finding), a «Break» button that logs a JS error and
fetches a missing API (404), and in `change` a banner inserted late that shifts the layout.
`/flaky` says «Ready to ship» only from the second visit of each viewport width (the page
asks `/flaky/hit?w=<innerWidth>`): with `retries` it passes on the second attempt (flaky).

Usage: python3 examples/ci/app.py [--port 8765] [--ready-delay 1]
"""
import argparse
import http.server
import time

PAGE = """<!doctype html><html lang="en"><meta charset="utf-8"><title>{title}</title>
<style>body{{font-family:system-ui,sans-serif;margin:32px;max-width:640px}}
label{{display:block;margin:8px 0}}button{{margin-top:8px}}</style>
<h1>{title}</h1>{body}</html>"""

LOGIN = PAGE.format(title="Sign in", body="""
<form id="f" action="/cart" method="get">
<label>Email <input name="email" aria-label="Email" type="email" required></label>
<label>Password <input aria-label="Password" type="password" required></label>
<button type="submit">Sign in</button>
</form>""")

CART = PAGE.format(title="Your cart", body="""
<p>Welcome back</p>
<ul><li>Nautaz T-shirt × 1</li></ul>
<label>Shipping <select aria-label="Shipping"><option>Standard</option><option>Express</option></select></label>
<p><a href="/checkout">Checkout</a></p>""")

CHECKOUT = PAGE.format(title="Checkout", body="""
<p id="state">Payment pending</p>
<button type="button" id="pay">Pay now</button>
<script>
document.getElementById('pay').addEventListener('click', () => {
  // The fixture never confirms: the deliberate failure of the example suite.
  document.getElementById('state').textContent = 'Payment declined';
});
</script>""")

ROUTES = {"/": LOGIN, "/login": LOGIN, "/cart": CART, "/checkout": CHECKOUT}

DIAG = """<!doctype html><html lang="en"><meta charset="utf-8"><title>Diagnostics</title>
<style>body{{font-family:system-ui,sans-serif;margin:32px;max-width:640px}}#banner{{height:120px;background:#ddd}}</style>
<h1>Diagnostics</h1>
<p id="intro">A page with a slow script, a cross-origin image and a broken button.</p>
<img src="http://localhost:{port}/pixel.png" alt="Pixel" width="40" height="40">
<button type="button" id="break">Break</button>
<input type="text" id="coupon" placeholder="">
<p id="out">Ready</p>
<script src="/asset/slow.js?ms={ms}"></script>
<script>
document.getElementById('break').addEventListener('click', () => {{
  fetch('/api/missing').catch(() => {{}});
  document.getElementById('out').textContent = 'Broken';
  undefinedFunctionCall();
}});
{shift}
</script></html>"""

SHIFT = """setTimeout(() => {
  const banner = document.createElement('div');
  banner.id = 'banner';
  banner.textContent = 'Late banner';
  document.body.insertBefore(banner, document.getElementById('intro'));
}, 400);"""

PIXEL = bytes.fromhex(
    "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
    "0000000d4944415478da63f8cfc0f01f0005000201a5d1e7cd0000000049454e44ae426082")


FLAKY = """<!doctype html><html lang="en"><meta charset="utf-8"><title>Release</title>
<h1>Release</h1><p id="status">Checking</p>
<script>
fetch('/flaky/hit?w=' + window.innerWidth).then(r => r.text()).then(t => {
  document.getElementById('status').textContent = t;
});
</script></html>"""

FLAKY_SEEN = set()


def query_ms(raw_path, default):
    """`ms=N` of a query string (bounded to 5 s)."""
    query = raw_path.split("?", 1)[1] if "?" in raw_path else ""
    for part in query.split("&"):
        key, _, value = part.partition("=")
        if key == "ms":
            try:
                return min(int(value), 5000)
            except ValueError:
                return default
    return default


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--ready-delay", type=float, default=1.0)
    args = parser.parse_args()
    ready_at = time.monotonic() + args.ready_delay

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?", 1)[0]
            if path == "/healthz":
                ready = time.monotonic() >= ready_at
                self.send(200 if ready else 503, "ok" if ready else "starting", "text/plain")
            elif path in ROUTES:
                self.send(200, ROUTES[path], "text/html; charset=utf-8")
            elif path == "/diag":
                change = "variant=change" in self.path
                body = DIAG.format(port=args.port, ms=900 if change else 300,
                                   shift=SHIFT if change else "")
                self.send(200, body, "text/html; charset=utf-8")
            elif path == "/asset/slow.js":
                time.sleep(query_ms(self.path, 300) / 1000)
                self.send(200, "window.slowLoaded = true;", "application/javascript")
            elif path == "/pixel.png":
                self.send(200, PIXEL, "image/png")
            elif path == "/flaky":
                self.send(200, FLAKY, "text/html; charset=utf-8")
            elif path == "/flaky/hit":
                key = self.path.split("?", 1)[1] if "?" in self.path else ""
                ready = key in FLAKY_SEEN
                FLAKY_SEEN.add(key)
                self.send(200, "Ready to ship" if ready else "Not yet", "text/plain; charset=utf-8")
            else:
                self.send(404, "not found", "text/plain")

        def send(self, code, body, content_type):
            data = body if isinstance(body, bytes) else body.encode()
            self.send_response(code)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print(f"fixture app on http://127.0.0.1:{args.port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
