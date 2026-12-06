#!/usr/bin/env python3
"""F32 Gherkin runner E2E against a real daemon.

Starts a local fixture server, `nautaz serve` under Xephyr, and runs the native
Gherkin subcommand without DISPLAY. Checks Background, Scenario Outline, secrets,
accessible-name clicks, waits, screenshots, console allowlisting, tags, JSON/JUnit
reports, exit codes and unknown steps. No secrets are printed.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2_gherkin.py $PWD/target/debug/nautaz
  python3 examples/e2e_s2_gherkin.py $PWD/target/debug/nautaz --display :1

Without a display `serve` runs the native headless mode (spec 004).
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import threading
import time

SECRET = "s3cr3t-gherkin-value"

PAGE = """<!doctype html><meta charset="utf-8"><title>Gherkin fixture</title>
<style>body{margin:20px;font:16px sans-serif}label{display:block;margin:10px 0}</style>
<label>Email <input aria-label="Email" autocomplete="off"></label>
<label>Password <input aria-label="Password" type="password"></label>
<button id="submit" type="button">Entrar</button>
<div id="result"></div>
<script>
document.getElementById('submit').addEventListener('click', () => {
  const password = document.querySelector('[aria-label="Password"]').value;
  document.getElementById('result').textContent = password ? 'Bienvenido' : 'Falta password';
  console.error('expected-console-error');
});
</script>
"""

FAIL_FEATURE = """# language: es
Característica: Falla deliberada
  Escenario: paso desconocido
    Dado un espacio limpio de 800 por 600
    Y este paso no existe
"""

PARSE_FEATURE = """# language: xx
Característica: Idioma no soportado
"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = PAGE.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=20.0, interval=0.05):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


def start_xephyr(display, session):
    number = display.lstrip(":").split(".")[0]
    socket_path = pathlib.Path("/tmp/.X11-unix") / ("X" + number)
    lock_file = pathlib.Path(f"/tmp/.X{number}-lock")
    if shutil.which("xdpyinfo"):
        probe = subprocess.run(
            ["xdpyinfo", "-display", display],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if probe.returncode == 0:
            raise SystemExit(f"{display} is already in use")
    if lock_file.exists() or socket_path.exists():
        raise SystemExit(f"stale X lock/socket for {display}")
    log = open(session / "xephyr.log", "wb")
    process = subprocess.Popen(
        ["Xephyr", display, "-screen", "1400x900", "-ac", "-noreset"],
        stdout=log,
        stderr=log,
    )
    (session / "xephyr.pid").write_text(f"{process.pid}\n")
    log.close()
    if not wait_until(lambda: socket_path.exists(), 10):
        process.terminate()
        raise SystemExit("Xephyr did not create its socket")
    return process


def terminate(process, name, timeout=5):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        print(f"{name} did not stop; killing PID {process.pid}", file=sys.stderr)
        process.kill()
        process.wait()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--xephyr", metavar="DISPLAY")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    root = pathlib.Path(__file__).resolve().parent.parent
    feature = root / "examples" / "features" / "login.feature"
    session = pathlib.Path(f"/tmp/nautaz-e2e-gherkin-{os.getpid()}")
    session.mkdir(mode=0o700)
    (session / "home").mkdir()
    (session / "tmp").mkdir()
    (session / "artifacts").mkdir()
    socket_path = session / "nautaz.sock"
    profile = session / "profile"
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    xephyr = None
    serve = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    def env(with_display=True):
        value = os.environ.copy()
        if with_display and display:
            value["DISPLAY"] = display
        else:
            value.pop("DISPLAY", None)
        value["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(session / "home")
        value["TMPDIR"] = str(session / "tmp")
        value["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        value["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")
        value.pop("NAUTAZ_SECRET_PASSWORD", None)
        return value

    def run_gherkin(feature_path, extra, with_display=False, use_secret=True, secret_env=None):
        command = [
            str(binary),
            "gherkin",
            str(feature_path),
            "--socket",
            str(socket_path),
            "--base-url",
            base,
            "--allow-console-error",
            "expected-console-error",
        ]
        if use_secret:
            command.extend(["--secret", f"PASSWORD={SECRET}"])
        command.extend(extra)
        run_env = env(with_display)
        if secret_env:
            run_env["NAUTAZ_SECRET_PASSWORD"] = secret_env
        completed = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=60,
            env=run_env,
        )
        return completed

    try:
        display = args.display or os.environ.get("DISPLAY")
        if args.xephyr:
            xephyr = start_xephyr(args.xephyr, session)
            display = args.xephyr
        if not display:
            print("no display: serve runs headless")

        with open(session / "serve.stdout", "wb") as stdout, open(
            session / "serve.stderr", "wb"
        ) as stderr:
            serve = subprocess.Popen(
                [str(binary), "serve", "--socket", str(socket_path), "--profile", str(profile)],
                stdin=subprocess.DEVNULL,
                stdout=stdout,
                stderr=stderr,
                env=env(True),
            )
        (session / "serve.pid").write_text(f"{serve.pid}\n")
        assert wait_until(lambda: socket_path.exists(), 20), "serve socket timeout"

        json_path = session / "report.json"
        junit_path = session / "report.xml"
        completed = run_gherkin(
            feature,
            ["--tags", "@smoke", "--tags", "~@skip", "--json-report", str(json_path), "--junit", str(junit_path)],
        )
        check(
            "gherkin runs without DISPLAY and exits 0",
            completed.returncode == 0,
            {"code": completed.returncode, "stdout": completed.stdout, "stderr": completed.stderr},
        )
        check(
            "tag filter excludes @skip scenario",
            completed.returncode == 0
            and "Summary: 2 scenarios, 2 passed, 0 failed" in completed.stdout,
            completed.stdout,
        )
        check(
            "secret value is absent from human output",
            SECRET not in completed.stdout and SECRET not in completed.stderr,
            "redacted",
        )
        report = json.loads(json_path.read_text()) if json_path.exists() else {}
        check(
            "JSON report has feature/scenario/step statuses, tags and durations",
            report.get("feature") == "Login de agente"
            and report.get("status") == "passed"
            and len(report.get("scenarios", [])) == 2
            and all(scenario["status"] == "passed" for scenario in report["scenarios"])
            and all(step["status"] == "passed" for scenario in report["scenarios"] for step in scenario["steps"])
            and all("@smoke" in scenario["tags"] for scenario in report["scenarios"])
            and all("durationMs" in scenario for scenario in report["scenarios"]),
            report,
        )
        check(
            "JSON report redacts the secret",
            json_path.exists() and SECRET not in json_path.read_text(),
            "redacted",
        )
        xml = junit_path.read_text() if junit_path.exists() else ""
        check(
            "JUnit XML has two test cases and a failure-free suite",
            xml.startswith("<?xml")
            and 'tests="2"' in xml
            and 'failures="0"' in xml
            and xml.count("<testcase ") == 2
            and "@smoke" in xml
            and SECRET not in xml,
            xml[:500],
        )
        check(
            "Gherkin step screenshot writes evidence",
            any((session / "artifacts").glob("*.png")),
            list((session / "artifacts").glob("*.png")),
        )

        env_run = run_gherkin(
            feature,
            ["--tags", "@smoke", "--tags", "~@skip"],
            use_secret=False,
            secret_env=SECRET,
        )
        check(
            "NAUTAZ_SECRET_<NAME> fallback resolves the secret",
            env_run.returncode == 0
            and "Summary: 2 scenarios, 2 passed, 0 failed" in env_run.stdout
            and SECRET not in env_run.stdout
            and SECRET not in env_run.stderr,
            {"code": env_run.returncode, "stdout": env_run.stdout, "stderr": env_run.stderr},
        )

        fail_path = session / "fail.feature"
        fail_path.write_text(FAIL_FEATURE)
        failed = run_gherkin(fail_path, ["--json-report", str(session / "fail.json")])
        failed_report = json.loads((session / "fail.json").read_text())
        check(
            "unknown step fails with exit 1 and a precise report",
            failed.returncode == 1
            and failed_report["status"] == "failed"
            and "UNKNOWN_STEP" in json.dumps(failed_report)
            and SECRET not in json.dumps(failed_report),
            {"code": failed.returncode, "report": failed_report},
        )

        parse_path = session / "parse.feature"
        parse_path.write_text(PARSE_FEATURE)
        parsed = run_gherkin(parse_path, [])
        check(
            "parse error exits 2",
            parsed.returncode == 2 and "GHERKIN_PARSE" in parsed.stderr,
            {"code": parsed.returncode, "stderr": parsed.stderr},
        )

        logs = (session / "serve.stdout").read_text(errors="replace") + (
            session / "serve.stderr"
        ).read_text(errors="replace") + completed.stdout + completed.stderr + failed.stdout + failed.stderr
        check("secret is absent from daemon and runner logs", SECRET not in logs, "redacted")

        shutdown = subprocess.run(
            [str(binary), "cli", "shutdown", "--socket", str(socket_path)],
            capture_output=True,
            text=True,
            timeout=20,
            env=env(False),
        )
        check(
            "daemon shutdown",
            shutdown.returncode == 0 and json.loads(shutdown.stdout)["result"]["shuttingDown"] is True,
            shutdown.stdout,
        )
        serve.wait(timeout=20)
        check("serve exits cleanly", serve.returncode == 0, serve.returncode)
        check("socket removed", not socket_path.exists())
        serve = None
    finally:
        terminate(serve, "nautaz serve")
        server.shutdown()
        server.server_close()
        if xephyr is not None:
            terminate(xephyr, "Xephyr")
        for pid_file in session.glob("*.pid"):
            pid_file.unlink()

    failed_checks = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed_checks)}/{len(results)} checks passed")
    if failed_checks:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS F32 Gherkin runner")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
