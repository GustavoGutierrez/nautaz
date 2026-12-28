"""Spec 059: a release published by a local HTTPS server, for the update E2Es.

The certificate authority and the release key are made for the run. Only a debug build of
Nautaz accepts them (`NAUTAZ_TEST_RELEASE_URL`, `_CA` and `_KEY`).
"""
import http.server
import json
import os
import pathlib
import shutil
import ssl
import subprocess
import sys
import tarfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPO = "GustavoGutierrez/nautaz"
PUBLISHED = "2026-12-28T10:00:00Z"


def certificates(folder):
    """A disposable authority and a certificate of `localhost`."""
    def openssl(*args):
        subprocess.run(["openssl", *map(str, args)], check=True, capture_output=True, cwd=folder)

    ec = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes"]
    openssl("req", "-x509", *ec, "-keyout", "ca.key", "-out", "ca.pem", "-days", "2", "-subj", "/CN=Nautaz test CA")
    openssl("req", *ec, "-keyout", "server.key", "-out", "server.csr", "-subj", "/CN=localhost")
    (folder / "ext").write_text("subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\n")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial",
            "-days", "2", "-extfile", "ext", "-out", "server.pem")
    return folder / "ca.pem"


class Shelf:
    """The HTTPS server: `release` is /latest.json, `files` the assets by name."""

    def __init__(self, folder):
        self.release, self.files, self.requests = None, {}, []
        self.altered, self.redirect, self.slow, self.hang = None, None, None, False
        shelf = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):  # noqa: N802 - http.server
                name = self.path.rsplit("/", 1)[1]
                shelf.requests.append((name, dict(self.headers)))
                while shelf.hang:
                    time.sleep(0.05)
                if name == "latest.json":
                    return self.reply(shelf.release)
                if shelf.redirect:
                    self.send_response(302)
                    self.send_header("Location", f"{shelf.redirect}/{name}")
                    self.send_header("Content-Length", "0")
                    return self.end_headers()
                path = shelf.files.get(name)
                if path is None:
                    return self.reply(None)
                self.send_response(200)
                self.send_header("Content-Length", str(path.stat().st_size))
                self.end_headers()
                try:
                    with open(path, "rb") as file:
                        first = True
                        while block := file.read(1 << 18):
                            if first and shelf.altered == name:
                                block = block[:100] + bytes([block[100] ^ 1]) + block[101:]
                            first = False
                            self.wfile.write(block)
                            if shelf.slow:
                                time.sleep(shelf.slow)
                except OSError:
                    pass  # The client left: cancelled or cut.

            def reply(self, body):
                self.send_response(404 if body is None else 200)
                self.send_header("Content-Length", str(len(body or b"")))
                self.end_headers()
                self.wfile.write(body or b"")

            def log_message(self, *args):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(folder / "server.pem", folder / "server.key")
        # The handshake happens in the thread of each request: a client that leaves blocks nobody.
        self.server.socket = context.wrap_socket(self.server.socket, server_side=True, do_handshake_on_connect=False)
        self.base = f"https://localhost:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def downloaded(self):
        return [name for name, _ in self.requests if name != "latest.json"]


class Publisher:
    """Signs the real packages and puts them on the shelf, with the scripts of a release."""

    def __init__(self, work, tool):
        """`tool` is any Nautaz executable, for its keys and signatures."""
        self.work, self.tool = work, str(tool)
        self.key = self.make_key("release")

    def nautaz(self, *args):
        done = subprocess.run([self.tool, *map(str, args)], capture_output=True, text=True, check=False)
        assert done.returncode == 0, (args, done.stdout, done.stderr)
        return json.loads(done.stdout.splitlines()[-1])

    def make_key(self, name):
        self.nautaz("update", "keygen", "--out", self.work / name)
        return self.work / name

    def prepare(self, packages, appimage=None):
        """The release folder of `packages`, with its engines signed and its AppImage."""
        engines = list(packages.glob("nautaz-engine-*.engine.json"))
        version, = {json.loads(engine.read_text())["nautazVersion"] for engine in engines}
        folder = self.work / f"release-{version}"
        folder.mkdir()
        # In the release workflow `packages` has the real AppImage: the stand-in never replaces it
        # there, nor is it written through a link to it.
        image = f"nautaz-{version}-x86_64.AppImage"
        for path in packages.iterdir():
            if path not in engines and path.name not in (image, f"{image}.sha256"):
                (folder / path.name).symlink_to(path)
        for engine in engines:
            signed = folder / engine.name.replace(".engine.json", ".signed.json")
            self.nautaz("engines", "sign", engine, "--key", f"{self.key}.key.json", "--out", signed)
        (folder / image).write_bytes(appimage or b"not built here")
        (folder / image).chmod(0o755)
        return version, folder

    def unsigned(self, version, folder):
        out = self.work / f"release-{version}.unsigned.json"
        subprocess.run([sys.executable, "-B", str(ROOT / "scripts/update_manifest.py"), "build", "--version", version,
                        "--dir", str(folder), "--repo", REPO, "--published", PUBLISHED, "--min-compatible", "0.10.0",
                        "--out", str(out)], check=True, stdout=subprocess.DEVNULL)
        return out

    def sign(self, shelf, version, folder, key=None, change=None):
        """The bytes of a signed latest.json whose files are on `shelf`."""
        plain = self.unsigned(version, folder)
        text = plain.read_text().replace(f"https://github.com/{REPO}/releases/download", shelf.base)
        # Firefox comes from another server (spec 047); a debug build only knows this one.
        text = text.replace("https://archive.mozilla.org", shelf.base)
        if change:
            document = json.loads(text)
            change(document)
            text = json.dumps(document)
        plain.write_text(text)
        out = self.work / "latest.json"
        self.nautaz("update", "sign-release", plain, "--key", f"{key or self.key}.key.json", "--out", out)
        return out.read_bytes()

    def env(self, shelf, ca):
        return {"NAUTAZ_TEST_RELEASE_URL": f"{shelf.base}/latest.json", "NAUTAZ_TEST_RELEASE_CA": str(ca),
                "NAUTAZ_TEST_RELEASE_KEY": f"{self.key}.pub.json"}


def unpack(archive, folder):
    folder.mkdir(parents=True, exist_ok=True)
    with tarfile.open(archive) as tar:
        tar.extractall(folder, filter="data")
    return next(folder.iterdir())


def remove(folder):
    if folder.exists():
        subprocess.run(["chmod", "-R", "u+w", str(folder)], check=False)
        shutil.rmtree(folder)


def clean_env(home, **extra):
    """The user's environment without anything of theirs: no display, bus, config or Nautaz variables."""
    env = {key: os.environ[key] for key in ("PATH", "LANG") if key in os.environ}
    return {**env, "HOME": str(home), "XDG_RUNTIME_DIR": str(home / "run"), "TMPDIR": str(home / "tmp"), **extra}
