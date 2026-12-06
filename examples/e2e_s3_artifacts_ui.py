#!/usr/bin/env python3
"""Spec 019 part C: «Grabaciones y capturas» in the desktop preferences, with real CEF and
the real window on the existing display (never Xephyr), its own socket and an isolated
HOME / NAUTAZ_CONFIG_DIR / NAUTAZ_ARTIFACTS / NAUTAZ_PROFILE under a fresh temp dir.

The `ui.artifacts` stdin hook drives the same code the section's controls run (type a
folder and press «Aplicar», «Restablecer», pick the default format, «Abrir carpeta» as a
dry run); engine actions run as cooperative tasks with `source:"ui"`. `nautaz cli
artifacts` over the window's socket checks what the host really saved.

Checked: rows with the defaults (NAUTAZ_ARTIFACTS origin), a recordings folder set from
the UI (via config, created 0700, saved in artifacts.json), a refused folder (/etc/x) and
a relative one shown inline without changing anything, an empty field as a no-op, the
default format mp4/vp9 and back to the built-in default, reset of the folder (the folder
is kept), the «Abrir carpeta» argv (dry run, no shell) and MP4 H.264 enabled exactly when
`capabilities.recording.ffmpeg.available`. «Archivos adjuntos»: the default upload limits
(4 GB / 8 GB), a smaller limit typed in MB from the UI (saved, applied to the next `upload`
with UPLOAD_TOO_LARGE), an unreadable size and a total below the per-file limit refused
inline, and «Restablecer» back to the defaults. Optionally a screenshot of the section.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_artifacts_ui.py $PWD/target/debug/nautaz [--shot PNG] [--monitor X]
"""
import argparse
import json
import os
import pathlib
import shutil
import stat
import subprocess
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--monitor")
    parser.add_argument("--shot", help="PNG path for a screenshot of the section")
    parser.add_argument("--keep", action="store_true")
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens briefly on the existing display)")
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(f"/tmp/nautaz-e2e-artui-{os.getpid()}")
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(mode=0o700)
    home = work / "home"
    home.mkdir()
    artifacts = work / "artifacts"
    config = work / "config"
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(artifacts), NAUTAZ_CONFIG_DIR=str(config),
               NAUTAZ_PROFILE=str(work / "profile"), NAUTAZ_UPLOADS=str(work / "uploads"))
    (work / "uploads").mkdir()
    with open(work / "uploads" / "big.bin", "wb") as handle:
        handle.truncate(3 * 1024 * 1024)
    # The X cookie stays where it is (HOME moves).
    xauth = pathlib.Path(os.environ.get("XAUTHORITY") or pathlib.Path.home() / ".Xauthority")
    if xauth.exists():
        env["XAUTHORITY"] = str(xauth)
    for kind in ("SCREENSHOTS", "RECORDINGS", "PDF", "EVIDENCE", "BASELINES", "HAR", "TRACES", "STATE"):
        env.pop(f"NAUTAZ_{kind}_DIR", None)
    env.pop("NAUTAZ_THEME", None)
    env.pop("NAUTAZ_UPLOAD_MAX_FILE_BYTES", None)
    env.pop("NAUTAZ_UPLOAD_MAX_TOTAL_BYTES", None)
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)

    def hook(params=None):
        return app.stdin("ui.artifacts", params or {})

    def section():
        return hook()["result"]

    def cli_dirs():
        out = subprocess.run([binary, "cli", "artifacts", '{"action":"dirs"}', "--socket", str(app.sock)],
                             capture_output=True, text=True, env=env, timeout=30)
        reply = json.loads(out.stdout)
        assert reply["ok"], reply
        return reply["result"]

    def row(sec, kind):
        return next(x for x in sec["rows"] if x["kind"] == kind)

    def option(sec, oid):
        return next(x for x in sec["options"] if x["id"] == oid)

    try:
        if not r.check("A0 window ready on its own socket", app.wait_ready()):
            return 1
        app.stdin("ui.settings", {"locale": "es"})
        opened = hook({"open": True})
        r.check("A1 ui.artifacts open is accepted", opened.get("ok"), opened)
        sec = wait_for(lambda: (lambda s: s if s["loaded"] and s["open"] and s["ffmpeg"]["loaded"] else None)(section()), 20)
        r.check("A1 the preferences open on the section; folders and ffmpeg load", sec, sec)
        sec = sec or section()
        rows = sec["rows"]
        r.check("A2 media rows Capturas and Grabaciones, then (spec 039) state, HAR and traces under «Otros datos»",
                [(x["kind"], x["label"], x["group"]) for x in rows] == [
                    ("screenshots", "Capturas", "media"), ("recordings", "Grabaciones", "media"),
                    ("state", "Archivos de estado", "data"), ("har", "Archivos HAR", "data"), ("traces", "Trazas", "data")], rows)
        r.check("039 R3 the state row says it holds sessions and is never pruned",
                "nunca" in (row(sec, "state")["note"] or "") and row(sec, "har")["note"] is None, row(sec, "state"))
        r.check("039 R3 data rows default to <artifacts>/state|har|traces",
                all(row(sec, k)["path"] == str(artifacts / k) for k in ("state", "har", "traces")),
                [row(sec, k)["path"] for k in ("state", "har", "traces")])
        r.check("A2 defaults: under NAUTAZ_ARTIFACTS, nothing saved, reset disabled",
                all(x["via"] == "artifacts" and x["viaText"] == "Dentro de NAUTAZ_ARTIFACTS" and x["saved"] is None
                    and not x["resetEnabled"] and x["path"].startswith(str(artifacts)) for x in rows), rows)
        r.check("A2 recordings default folder is <artifacts>/recordings",
                row(sec, "recordings")["path"] == str(artifacts / "recordings"), row(sec, "recordings"))
        r.check("A2 default format WebM VP8 (built-in) selected",
                sec["defaults"] == {"format": "webm", "codec": "vp8", "via": "default"}
                and option(sec, "webm-vp8")["selected"] and option(sec, "webm-vp8")["builtin"], sec["defaults"])
        caps = app.call("capabilities")["recording"]
        available = bool((caps.get("ffmpeg") or {}).get("available"))
        h264 = option(sec, "mp4-h264")
        r.check(f"A3 MP4 H.264 enabled iff capabilities.recording.ffmpeg.available ({available})",
                h264["enabled"] == available and (available or (h264["reason"] and (caps["ffmpeg"].get("reason") or "") in h264["reason"])),
                {"option": h264, "ffmpeg": caps.get("ffmpeg")})
        r.check("A3 the other formats are enabled",
                all(option(sec, o)["enabled"] for o in ("webm-vp8", "webm-vp9", "mp4-vp9")), sec["options"])

        # Set the recordings folder from the UI.
        target = home / "Vídeos" / "nautaz"
        ok = hook({"set": {"kind": "recordings", "path": f"  {target}  "}})
        res = ok.get("result") or {}
        rec = row(res.get("section") or sec, "recordings")
        r.check("A4 «Aplicar» saves the folder through the protocol (trimmed)",
                ok.get("ok") and res["artifacts"]["changed"] == ["recordings"] and rec["path"] == str(target)
                and rec["via"] == "config" and rec["viaText"] == "Guardada en preferencias" and rec["resetEnabled"], ok)
        dirs = cli_dirs()
        r.check("A4 `nautaz cli artifacts dirs` over the socket: via config, saved",
                dirs["dirs"]["recordings"]["via"] == "config" and dirs["dirs"]["recordings"]["path"] == str(target)
                and dirs["dirs"]["recordings"]["saved"] == str(target), dirs["dirs"]["recordings"])
        mode = stat.S_IMODE(target.stat().st_mode) if target.is_dir() else None
        r.check("A4 the folder exists with mode 0700", mode == 0o700, oct(mode) if mode is not None else None)
        r.check("A4 saved in <config>/artifacts.json", (config / "artifacts.json").is_file()
                and str(target) in (config / "artifacts.json").read_text(encoding="utf-8"), list(config.glob("*")))
        r.check("A4 the row says the folder exists (Abrir carpeta enabled)", rec["exists"], rec)

        # Refused and invalid folders: inline error, nothing changes.
        bad = hook({"set": {"kind": "recordings", "path": "/etc/x"}})
        err = bad.get("error") or {}
        last = (err.get("section") or {}).get("lastError") or {}
        r.check("A5 /etc/x is refused (ARTIFACT_DIR_REFUSED) and shown under the row",
                err.get("code") == "ARTIFACT_DIR_REFUSED" and last.get("kind") == "recordings"
                and last.get("text", "").startswith("Nautaz no guarda en esa carpeta"), bad)
        r.check("A5 nothing changed and /etc/x was not created",
                cli_dirs()["dirs"]["recordings"]["path"] == str(target) and not pathlib.Path("/etc/x").exists())
        rel = hook({"set": {"kind": "recordings", "path": "Vídeos/otra"}})
        err = rel.get("error") or {}
        r.check("A6 a relative path is refused in the window without sending",
                err.get("code") == "INVALID_ARGUMENT" and err["message"] == "Escribe una ruta absoluta (empieza por /)."
                and (err.get("section") or {}).get("lastError", {}).get("kind") == "recordings"
                and cli_dirs()["dirs"]["recordings"]["path"] == str(target)
                and not (work / "Vídeos").exists(), rel)
        empty = hook({"set": {"kind": "recordings", "path": "   "}})
        r.check("A6 an empty field is a no-op", empty.get("ok") and empty["result"]["sent"] is False
                and cli_dirs()["dirs"]["recordings"]["path"] == str(target), empty)

        # Default format.
        d = hook({"defaults": {"format": "mp4", "codec": "vp9"}})
        dsec = (d.get("result") or {}).get("section") or {}
        r.check("A7 choosing MP4 VP9 saves it (setDefaults) and selects it",
                d.get("ok") and dsec["defaults"] == {"format": "mp4", "codec": "vp9", "via": "config"}
                and option(dsec, "mp4-vp9")["selected"] and not option(dsec, "webm-vp8")["selected"], d)
        r.check("A7 `artifacts dirs` over the socket reports mp4/vp9 via config",
                cli_dirs()["recordingDefaults"] == {"format": "mp4", "codec": "vp9", "via": "config"}, cli_dirs()["recordingDefaults"])
        h = hook({"defaults": {"format": "mp4", "codec": "h264"}})
        if available:
            r.check("A8 MP4 H.264 can be chosen (ffmpeg available)", h.get("ok")
                    and cli_dirs()["recordingDefaults"]["codec"] == "h264", h)
        else:
            r.check("A8 MP4 H.264 is refused while disabled (OPTION_DISABLED + reason), nothing saved",
                    (h.get("error") or {}).get("code") == "OPTION_DISABLED" and h["error"]["message"]
                    and cli_dirs()["recordingDefaults"]["codec"] == "vp9", h)
        back = hook({"defaults": "reset"})
        r.check("A9 the built-in default (WebM VP8) forgets the saved format",
                back.get("ok") and cli_dirs()["recordingDefaults"] == {"format": "webm", "codec": "vp8", "via": "default"}
                and option(back["result"]["section"], "webm-vp8")["selected"], back)

        # «Abrir carpeta» (dry run) and «Restablecer».
        o = hook({"openFolder": "recordings", "dryRun": True})
        r.check("A10 «Abrir carpeta» argv is xdg-open + the folder (no shell), not spawned",
                o.get("ok") and o["result"]["argv"] == ["xdg-open", str(target)] and o["result"]["spawned"] is False, o)
        rs = hook({"reset": "recordings"})
        rrow = row((rs.get("result") or {}).get("section") or sec, "recordings")
        r.check("A11 «Restablecer» goes back to <artifacts>/recordings",
                rs.get("ok") and rrow["via"] == "artifacts" and rrow["saved"] is None and rrow["path"] == str(artifacts / "recordings")
                and rrow["input"] == str(artifacts / "recordings") and not rrow["resetEnabled"], rs)
        r.check("A11 over the socket too; the old folder is kept",
                cli_dirs()["dirs"]["recordings"]["via"] == "artifacts" and target.is_dir())
        r.check("A11 the inline error is gone after a successful change", rs.get("ok") and rs["result"]["section"]["lastError"] is None, rs)

        # Spec 039 (R3): the state, HAR and traces folders from the same section.
        state_dir = home / ".auth" / "nautaz"
        st = hook({"set": {"kind": "state", "path": str(state_dir)}})
        srow = row(((st.get("result") or {}).get("section") or sec), "state")
        r.check("039 R3 «Aplicar» on the state row saves it (via config)",
                st.get("ok") and st["result"]["artifacts"]["changed"] == ["state"] and srow["path"] == str(state_dir)
                and srow["via"] == "config" and srow["resetEnabled"], st)
        r.check("039 R3 `artifacts dirs` over the socket: state via config",
                cli_dirs()["dirs"]["state"]["path"] == str(state_dir) and cli_dirs()["dirs"]["state"]["via"] == "config")
        caps_state = app.call("capabilities")["state"]
        r.check("039 R3 capabilities.state.stateDir follows the folder saved from the window",
                caps_state.get("stateDir") == str(state_dir), caps_state.get("stateDir"))
        hr = hook({"set": {"kind": "har", "path": str(home / "har")}})
        r.check("039 R3 «Aplicar» on the HAR row", hr.get("ok") and cli_dirs()["dirs"]["har"]["path"] == str(home / "har"), hr)
        bad = hook({"set": {"kind": "traces", "path": "/etc/trazas"}})
        last = ((bad.get("error") or {}).get("section") or {}).get("lastError") or {}
        r.check("039 R3 a refused traces folder is shown under its own row",
                (bad.get("error") or {}).get("code") == "ARTIFACT_DIR_REFUSED" and last.get("kind") == "traces"
                and not pathlib.Path("/etc/trazas").exists(), bad)
        o = hook({"openFolder": "state", "dryRun": True})
        r.check("039 R3 «Abrir carpeta» of the state row (dry run)",
                o.get("ok") and o["result"]["argv"] == ["xdg-open", str(state_dir)] and o["result"]["spawned"] is False, o)
        for kind in ("state", "har"):
            rs = hook({"reset": kind})
            r.check(f"039 R3 «Restablecer» of {kind} goes back to <artifacts>/{kind}",
                    rs.get("ok") and row(rs["result"]["section"], kind)["path"] == str(artifacts / kind)
                    and cli_dirs()["dirs"][kind]["via"] == "artifacts", rs)
        pdf = hook({"set": {"kind": "pdf", "path": str(home / "pdf")}})
        r.check("039 R3 kinds without a row (pdf) are refused by the hook",
                (pdf.get("error") or {}).get("code") == "INVALID_ARGUMENT", pdf)

        # «Archivos adjuntos»: upload size limits.
        mib = 1024 * 1024
        up = section()["uploads"]
        r.check("U1 attachments: defaults 4 GB / 8 GB, by default, reset disabled",
                up["loaded"] and up["maxFileText"] == "4 GB" and up["maxTotalText"] == "8 GB"
                and up["inputs"] == {"maxFile": "4 GB", "maxTotal": "8 GB"}
                and up["viaText"]["maxFileBytes"] == "Por defecto" and not up["resetEnabled"]
                and up["defaultText"] == "Por defecto: 4 GB por archivo, 8 GB en total.", up)
        space = app.call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        before = app.raw("upload", {"space": space, "files": ["big.bin"]})
        app.raw("upload", {"space": space, "files": []})
        u = hook({"uploads": {"maxFile": "2 MB", "maxTotal": "10 MB"}})
        usec = ((u.get("result") or {}).get("section") or {}).get("uploads") or {}
        r.check("U2 «Aplicar» saves 2 MB / 10 MB through the protocol",
                u.get("ok") and u["result"]["artifacts"]["changed"] == ["uploadLimits"]
                and usec.get("maxFileBytes") == 2 * mib and usec.get("maxTotalBytes") == 10 * mib
                and usec["viaText"]["maxFileBytes"] == "Guardado en preferencias" and usec["resetEnabled"], u)
        after = app.raw("upload", {"space": space, "files": ["big.bin"]})
        r.check("U3 the next upload over 2 MB is refused (UPLOAD_TOO_LARGE), no restart",
                before.get("ok") and (after.get("error") or {}).get("code") == "UPLOAD_TOO_LARGE"
                and after["error"]["maxFileBytes"] == 2 * mib, (before, after))
        r.check("U3 saved under `uploads` in artifacts.json",
                '"uploads"' in (config / "artifacts.json").read_text(encoding="utf-8"))
        bad = hook({"uploads": {"maxFile": "mucho"}})
        last = ((bad.get("error") or {}).get("section") or {}).get("uploads", {}).get("lastError") or {}
        r.check("U4 an unreadable size is refused in the window without sending",
                (bad.get("error") or {}).get("code") == "INVALID_ARGUMENT" and last.get("field") == "maxFile"
                and "500 MB" in last.get("text", "")
                and cli_dirs()["uploadLimits"]["maxFileBytes"] == 2 * mib, bad)
        below = hook({"uploads": {"maxFile": "2 MB", "maxTotal": "1 MB"}})
        last = ((below.get("error") or {}).get("section") or {}).get("uploads", {}).get("lastError") or {}
        r.check("U5 a total below the per-file limit is refused under the total field",
                (below.get("error") or {}).get("code") == "INVALID_ARGUMENT" and last.get("field") == "maxTotal", below)
        rs = hook({"uploads": "reset"})
        rup = ((rs.get("result") or {}).get("section") or {}).get("uploads") or {}
        again = app.raw("upload", {"space": space, "files": ["big.bin"]})
        app.raw("upload", {"space": space, "files": []})
        r.check("U6 «Restablecer» goes back to 4 GB / 8 GB and the upload is accepted again",
                rs.get("ok") and rup.get("saved") is None and rup.get("inputs") == {"maxFile": "4 GB", "maxTotal": "8 GB"}
                and rup.get("lastError") is None and again.get("ok")
                and cli_dirs()["uploadLimits"]["via"]["maxFileBytes"] == "default", (rs, again))
        app.raw("space.close", {"space": space})

        # Screenshot of the section.
        if options.shot:
            wid = own_window(app.process.pid)
            hook({"set": {"kind": "screenshots", "path": str(home / "Imágenes" / "nautaz")}})
            hook({"open": True})
            time.sleep(1.5)
            shot = pathlib.Path(options.shot)
            shot.parent.mkdir(parents=True, exist_ok=True)
            if wid:
                subprocess.run(["import", "-window", wid, str(shot)], check=False)
            r.check("A12 screenshot of the section", shot.is_file(), str(shot))
            hook({"reset": "screenshots"})
        hook({"open": False})
        r.check("A13 the window is still responsive", app.raw("capabilities", timeout=10).get("ok"))
    finally:
        app.stop()
        if not options.keep:
            shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
