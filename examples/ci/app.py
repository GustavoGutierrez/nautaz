#!/usr/bin/env python3
"""Local fixture app for the Nautaz CI example (spec 044-B E05).

A tiny shop with a sign-in, a cart and a checkout, served on 127.0.0.1 only. It stands in for
your staging site: point `STAGING_URL` at the real one instead. `/healthz` answers 200 once the
app is ready (the readiness wait polls it); `READY_DELAY` seconds delay that on purpose so the
wait is exercised. The checkout never confirms the order: `known-failure.feature` fails on it
on purpose.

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
            else:
                self.send(404, "not found", "text/plain")

        def send(self, code, body, content_type):
            data = body.encode()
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
