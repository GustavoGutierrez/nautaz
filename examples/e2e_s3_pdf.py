#!/usr/bin/env python3
"""Spec 008 `pdf`: print the whole document to PDF through Chromium's print pipeline, with
real CEF and local fixtures only.

- Default print: file under `<artifacts>/pdf/`, `%PDF-` header, bytes/sha256 match, 0600,
  more than one page for tall content, A4 portrait MediaBox.
- `@media print` vs `media:"screen"` (text via `pdftotext`; GAP if it is missing), and the
  space emulation (`colorScheme:dark`) kept during and after a screen print.
- Paper presets, landscape, custom inches, `preferCssPageSize` with `@page size`,
  `pageRanges`, margins and the default header/footer.
- Errors: invalid params (INVALID_ARGUMENT / unknown fields), pageRanges past the end
  (PDF_FAILED), DIALOG_OPEN, lease gating.
- Surfaces: daemon socket, `nautaz cli pdf`, MCP `observe` and a `plan` step; evidence
  records the op; `capabilities.pdf`.

Runs headless without any window (`serve --headless` when DISPLAY is unset); never pass
--xephyr.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_pdf.py $PWD/target/debug/nautaz
"""
import hashlib
import os
import pathlib
import re
import shutil
import stat
import subprocess
import time

from gate_common import Daemon, Fixture, Mcp, run_gate, wait_until

STYLE = """<style>
body{font:16px sans-serif;margin:24px}
.print-only{display:none}
@media print { .screen-only{display:none} .print-only{display:block} }
.dark-only{display:none}
@media (prefers-color-scheme: dark) { .dark-only{display:block} }
</style>"""
FILLER = "\n".join(f"<p>Filler paragraph {i:03d} with enough words to wrap the line.</p>" for i in range(160))
TALL = f"""<!doctype html><html><head><meta charset="utf-8"><title>PdfHeaderTitle</title>{STYLE}</head>
<body><h1>Report</h1>
<p class="screen-only">SCREENONLYMARK</p>
<p class="print-only">PRINTONLYMARK</p>
<p class="dark-only">DARKONLYMARK</p>
{FILLER}
<p>ENDMARK</p></body></html>"""
CSS_PAGE = """<!doctype html><meta charset="utf-8"><title>CssPage</title>
<style>@page { size: 5in 5in; margin: 0.25in }</style><p>CSSPAGEMARK</p>"""
ALERT = """<!doctype html><meta charset="utf-8"><title>Alert</title>
<p>alert soon</p><script>setTimeout(() => alert('blocking'), 200)</script>"""

MEDIABOX = re.compile(rb"/MediaBox\s*\[\s*([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s*\]")


def media_box(path):
    """(width, height) in points of the first page."""
    match = MEDIABOX.search(pathlib.Path(path).read_bytes())
    if not match:
        return None
    x0, y0, x1, y1 = (float(v) for v in match.groups())
    return round(x1 - x0), round(y1 - y0)


def pdf_pages(path):
    if not shutil.which("pdfinfo"):
        return None
    out = subprocess.run(["pdfinfo", str(path)], capture_output=True, text=True).stdout
    match = re.search(r"^Pages:\s+(\d+)", out, re.M)
    return int(match.group(1)) if match else None


def pdf_text(path):
    if not shutil.which("pdftotext"):
        return None
    return subprocess.run(["pdftotext", "-layout", str(path), "-"], capture_output=True, text=True).stdout


def near(size, expected, tolerance=2):
    return size is not None and all(abs(a - b) <= tolerance for a, b in zip(size, expected))


def body(session, r):
    fx = Fixture({"/tall": TALL, "/css": CSS_PAGE, "/alert": ALERT})
    headless = not os.environ.get("DISPLAY")
    d = Daemon(session, extra_args=("--headless",) if headless else ())
    assert d.ready(), d.stderr_path.read_text()
    have_text = shutil.which("pdftotext") is not None
    try:
        caps = d.call("capabilities")
        r.check("capabilities lists pdf and describes it",
                "pdf" in caps["commands"] and caps.get("pdf", {}).get("pipeline") == "cef-print-to-pdf"
                and caps["pdf"]["defaultMedia"] == "print", caps.get("pdf"))
        r.check("capabilities.artifacts.usage counts pdf", "pdf" in caps["artifacts"]["usage"], caps["artifacts"]["usage"])

        space = d.create_space(1000, 700)
        d.goto(space, fx.base + "/tall")

        # --- default print -------------------------------------------------------------------
        started = time.monotonic()
        doc = d.call("pdf", {"space": space})
        elapsed = time.monotonic() - started
        path = pathlib.Path(doc["path"])
        data = path.read_bytes() if path.is_file() else b""
        print(f"default pdf: {doc['bytes']} bytes, {doc.get('pages')} pages, {elapsed:.2f}s", flush=True)
        r.check("pdf: file exists under <artifacts>/pdf with a .pdf name",
                path.is_file() and path.parent == session.root / "artifacts" / "pdf" and path.suffix == ".pdf", doc["path"])
        r.check("pdf: starts with %PDF-", data.startswith(b"%PDF-"), data[:8])
        r.check("pdf: bytes and sha256 match the file",
                doc["bytes"] == len(data) and doc["sha256"] == hashlib.sha256(data).hexdigest(), doc)
        r.check("pdf: file mode is 0600", stat.S_IMODE(path.stat().st_mode) == 0o600, oct(path.stat().st_mode))
        external = pdf_pages(path)
        r.check("pdf: tall content prints more than one page", (doc.get("pages") or 0) > 1, doc.get("pages"))
        if external is None:
            r.gap("pdf: pages cross-checked with pdfinfo", "pdfinfo not installed")
        else:
            r.check("pdf: pages == pdfinfo Pages", doc.get("pages") == external, (doc.get("pages"), external))
        r.check("pdf: A4 portrait MediaBox (595x842 pt)", near(media_box(path), (595, 842)), media_box(path))
        r.check("pdf: result echoes media/paper/size/url/title",
                doc["media"] == "print" and doc["paper"] == "A4" and doc["size"] == {"widthIn": 8.27, "heightIn": 11.69}
                and doc["url"] == fx.base + "/tall" and doc["title"] == "PdfHeaderTitle" and doc["landscape"] is False, doc)

        # --- print vs screen media ----------------------------------------------------------------
        screen = d.call("pdf", {"space": space, "media": "screen"})
        if have_text:
            printed, shown = pdf_text(doc["path"]), pdf_text(screen["path"])
            r.check("media print: @media print applies (print-only shown, screen-only hidden)",
                    "PRINTONLYMARK" in printed and "SCREENONLYMARK" not in printed and "ENDMARK" in printed, printed[:300])
            r.check("media screen: screen styles (screen-only shown, print-only hidden)",
                    "SCREENONLYMARK" in shown and "PRINTONLYMARK" not in shown, shown[:300])
        else:
            r.gap("media print vs screen text", "pdftotext not installed")
            r.check("media screen produces a different document", screen["sha256"] != doc["sha256"])
        after = d.call("text", {"space": space})
        r.check("media screen: the page is back to normal screen rendering afterwards",
                "SCREENONLYMARK" in after["text"] and "PRINTONLYMARK" not in after["text"], after["text"][:200])

        d.call("emulation", {"space": space, "colorScheme": "dark"})
        dark = d.call("pdf", {"space": space, "media": "screen"})
        dark_after = d.call("text", {"space": space})
        status = d.status(space)
        if have_text:
            r.check("media screen keeps the space colorScheme feature in the PDF",
                    "DARKONLYMARK" in pdf_text(dark["path"]), pdf_text(dark["path"])[:200])
        r.check("emulation colorScheme survives a screen print",
                "DARKONLYMARK" in dark_after["text"] and status["emulation"].get("colorScheme") == "dark",
                (dark_after["text"][:120], status.get("emulation")))
        d.call("emulation", {"space": space, "reset": True})

        # --- paper, orientation, css page size ------------------------------------------------
        land = d.call("pdf", {"space": space, "landscape": True})
        r.check("landscape: A4 landscape MediaBox (842x595) and size swapped",
                near(media_box(land["path"]), (842, 595)) and land["size"] == {"widthIn": 11.69, "heightIn": 8.27},
                (media_box(land["path"]), land["size"]))
        letter = d.call("pdf", {"space": space, "paper": "Letter"})
        r.check("paper Letter: 612x792 pt", near(media_box(letter["path"]), (612, 792)), media_box(letter["path"]))
        custom = d.call("pdf", {"space": space, "paperWidth": 4, "paperHeight": 6})
        r.check("custom paper 4x6 in: 288x432 pt and paper=custom",
                near(media_box(custom["path"]), (288, 432)) and custom["paper"] == "custom", (media_box(custom["path"]), custom["paper"]))
        r.check("smaller paper needs more pages", custom.get("pages", 0) > doc.get("pages", 0), (custom.get("pages"), doc.get("pages")))
        scaled = d.call("pdf", {"space": space, "scale": 0.5})
        r.check("scale 0.5 needs fewer pages", scaled.get("pages", 99) < doc.get("pages", 0), (scaled.get("pages"), doc.get("pages")))

        d.goto(space, fx.base + "/css")
        css = d.call("pdf", {"space": space, "preferCssPageSize": True})
        plain = d.call("pdf", {"space": space})
        r.check("preferCssPageSize honors @page size 5in (360x360 pt)", near(media_box(css["path"]), (360, 360)), media_box(css["path"]))
        r.check("without preferCssPageSize the paper wins (A4)", near(media_box(plain["path"]), (595, 842)), media_box(plain["path"]))

        # --- ranges, margins, header/footer ---------------------------------------------------
        d.goto(space, fx.base + "/tall")
        first = d.call("pdf", {"space": space, "pageRanges": "1"})
        some = d.call("pdf", {"space": space, "pageRanges": "1-2, 4"})
        r.check("pageRanges 1 -> 1 page", first.get("pages") == 1, first.get("pages"))
        r.check("pageRanges '1-2, 4' -> 3 pages, normalized echo",
                some.get("pages") == 3 and some["pageRanges"] == "1-2,4", (some.get("pages"), some.get("pageRanges")))
        beyond = d.call("pdf", {"space": space, "pageRanges": "500"}, ok=False)
        r.check("pageRanges past the last page -> PDF_FAILED", beyond["code"] == "PDF_FAILED", beyond)
        none = d.call("pdf", {"space": space, "margins": "none"})
        boxed = d.call("pdf", {"space": space, "margins": {"top": 2, "bottom": 2, "left": 1, "right": 1}})
        r.check("margins none needs fewer pages than 2in custom margins",
                none.get("pages", 99) < boxed.get("pages", 0) and boxed["margins"] == "custom", (none.get("pages"), boxed.get("pages")))
        minimum = d.call("pdf", {"space": space, "margins": "minimum"})
        r.check("margins minimum accepted", minimum["margins"] == "minimum")
        if have_text:
            header = d.call("pdf", {"space": space, "headerFooter": True})
            r.check("headerFooter: default header shows the title, body text unchanged",
                    "PdfHeaderTitle" in pdf_text(header["path"]) and "PdfHeaderTitle" not in pdf_text(doc["path"]),
                    pdf_text(header["path"])[:200])
        else:
            r.gap("headerFooter text", "pdftotext not installed")
        outline = d.call("pdf", {"space": space, "outline": True, "tagged": False, "printBackground": False})
        r.check("outline/tagged/printBackground flags accepted and echoed",
                outline["outline"] is True and outline["tagged"] is False and outline["printBackground"] is False, outline)

        # --- invalid params ---------------------------------------------------------------------
        for params, code in [
            ({"space": space, "scale": 3}, "INVALID_ARGUMENT"),
            ({"space": space, "paper": "A4", "paperWidth": 5, "paperHeight": 5}, "INVALID_ARGUMENT"),
            ({"space": space, "paperWidth": 5}, "INVALID_ARGUMENT"),
            ({"space": space, "pageRanges": "3-1"}, "INVALID_ARGUMENT"),
            ({"space": space, "margins": {"left": 5, "right": 5}}, "INVALID_ARGUMENT"),
        ]:
            error = d.call("pdf", params, ok=False)
            r.check(f"invalid {sorted(k for k in params if k != 'space')} -> {code}", error["code"] == code, error)
        for params in [{"space": space, "headerTemplate": "<b>x</b>"}, {"space": space, "media": "tv"}, {"space": space, "bogus": 1}]:
            error = d.call("pdf", params, ok=False)
            r.check(f"rejected at parse: {sorted(k for k in params if k != 'space')}", error["code"] in ("COMMAND_ERROR", "INVALID_ARGUMENT"), error)
        unknown = d.call("pdf", {"space": "nope"}, ok=False)
        r.check("unknown space rejected", "Unknown space" in unknown["message"], unknown)

        # --- lease gating ---------------------------------------------------------------------
        lease = d.call("space.claim", {"space": space, "owner": "e2e-pdf", "ttlMs": 60000})["lease"]
        denied = d.call("pdf", {"space": space}, ok=False)
        wrong = d.call("pdf", {"space": space, "lease": "not-the-token"}, ok=False)
        granted = d.call("pdf", {"space": space, "lease": lease})
        r.check("lease: pdf without the lease -> LEASE_REQUIRED", denied["code"] == "LEASE_REQUIRED", denied)
        r.check("lease: wrong token -> LEASE_MISMATCH", wrong["code"] == "LEASE_MISMATCH", wrong)
        r.check("lease: with the token -> ok", pathlib.Path(granted["path"]).is_file())

        # --- plan step (uses the plan lease) ------------------------------------------------------
        plan = d.call("plan", {"space": space, "lease": lease,
                               "steps": [{"op": "pdf", "paper": "A5", "as": "doc"}, {"op": "text", "scope": "h1"}]})
        step = plan["steps"][0]
        r.check("plan: pdf step ok with the plan lease, A5 MediaBox",
                step["ok"] and near(media_box(step["result"]["path"]), (420, 595)), step)
        r.check("plan: `as` stores the pdf result", "doc" in plan.get("variables", {}), plan.get("variables", {}).keys())
        bad_step = d.call("plan", {"space": space, "lease": lease, "steps": [{"op": "pdf", "lease": lease}]}, ok=False)
        r.check("plan: pdf step with its own lease is rejected", bad_step["code"] == "INVALID_ARGUMENT", bad_step)
        d.call("space.release", {"space": space, "lease": lease})

        # --- evidence records the op, not replayed ------------------------------------------------
        d.call("evidence", {"space": space, "action": "start"})
        d.call("pdf", {"space": space})
        exported = d.call("evidence", {"space": space, "action": "export"})
        d.call("evidence", {"space": space, "action": "stop"})
        timeline = pathlib.Path(exported.get("dir", "")) / "timeline.json"
        text = timeline.read_text() if timeline.is_file() else str(exported)
        r.check("evidence: timeline records the pdf op", '"op": "pdf"' in text or '"op":"pdf"' in text, text[:300])

        # --- CLI and MCP ------------------------------------------------------------------------
        code, reply = d.cli("pdf", {"space": space, "paper": "Legal"})
        r.check("cli: nautaz cli pdf works (Legal 612x1008 pt)",
                code == 0 and reply.get("ok") and near(media_box(reply["result"]["path"]), (612, 1008)), reply)
        mcp = Mcp(d)
        try:
            tools = mcp.rpc("tools/list")["result"]["tools"]
            observe = next(t for t in tools if t["name"] == "observe")
            r.check("mcp: observe advertises pdf and its params",
                    "pdf" in observe["inputSchema"]["properties"]["action"]["enum"]
                    and "pageRanges" in observe["inputSchema"]["properties"], observe["inputSchema"]["properties"]["action"])
            is_error, result = mcp.tool("observe", {"action": "pdf", "space": space, "landscape": True})
            r.check("mcp: observe pdf returns a landscape PDF",
                    not is_error and result.get("landscape") is True and near(media_box(result["path"]), (842, 595)),
                    result)
        finally:
            mcp.close()

        # --- dialog open ----------------------------------------------------------------------
        d.goto(space, fx.base + "/alert")
        wait_until(lambda: d.status(space).get("dialog"), 5)
        blocked = d.call("pdf", {"space": space}, ok=False)
        r.check("dialog open -> DIALOG_OPEN", blocked["code"] == "DIALOG_OPEN", blocked)
        d.call("dialog", {"space": space, "action": "accept"})
        again = d.call("pdf", {"space": space})
        r.check("after the dialog is answered pdf works again", pathlib.Path(again["path"]).is_file())

        listing = sorted(p.name for p in (session.root / "artifacts" / "pdf").iterdir())
        r.check("no partial or foreign files in <artifacts>/pdf", all(n.endswith(".pdf") for n in listing), listing[:5])
        caps = d.call("capabilities")
        r.check("capabilities.artifacts.usage.pdf > 0 after exports", caps["artifacts"]["usage"]["pdf"] > 0, caps["artifacts"]["usage"])
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("pdf", body)
