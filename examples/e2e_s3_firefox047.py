#!/usr/bin/env python3
"""Spec 047 E2E: spaces of a real, unmodified Firefox next to Chromium.

The real daemon with `nautaz-firefox-executor`, which only a debug build of Nautaz takes from
the environment while Firefox is not a package. No display, no network beyond the local
fixture; every process gets a HOME of this session, so no profile of the user is touched.

    cargo build --locked --features desktop,recording      # or without CEF: no Chromium checks
    cargo build --locked -p nautaz-firefox
    env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_firefox047.py $PWD/target/debug/nautaz <folder with firefox/>

`<folder>`: where the official Linux archive of Mozilla was extracted, with `firefox/firefox`.
"""
import json
import os
import pathlib
import signal
import socket
import statistics
import struct
import subprocess
import sys
import threading
import time
import zlib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from gate_common import Daemon, Fixture, run_gate, wait_until  # noqa: E402

BLUE, RED = (10, 60, 120, 255), (200, 30, 40, 255)
FORM = """<!doctype html><meta charset=utf-8><title>Form</title><style>body{margin:0;background:rgb(10,60,120)}
#red{position:absolute;left:0;top:0;width:50px;height:40px;background:rgb(200,30,40)}main{position:absolute;top:60px;left:20px}</style>
<div id=red></div><main><h1>Ready</h1><label>Name <input id=name></label><label>Password <input id=pass type=password></label>
<textarea aria-label="Notes" rows=3></textarea><button id=greet>Greet</button><button id=count>Count</button><button id=size>Size</button><button id=later>Later</button>
<button id=alert>Alert</button><button id=confirm>Confirm</button><button id=popup>Popup</button><button id=close>Close</button>
<a href="#part">Part</a><a href="/next">Next</a><a id=push href="javascript:void 0">Push</a><a href="/blank" target=_blank>Tab</a>
<p id=out role=status></p><p id=keys></p><p id=mouse></p></main><script>
const $=id=>document.getElementById(id), say=t=>$('out').textContent=t; let n=0; const log=[];
$('greet').onclick=e=>say('Hello, '+$('name').value+(e.isTrusted?'':' (not trusted)'));
$('count').onclick=()=>say('count '+(++n)); $('size').onclick=()=>{const v=document.querySelector('textarea').value;say('size '+v.length+' '+(v===v.slice(0,5).repeat(v.length/5)))};
$('later').onclick=()=>setTimeout(()=>say('done later'),700);
$('alert').onclick=()=>{alert('hi');say('after alert')}; $('confirm').onclick=()=>say('confirm '+confirm('sure?')+' '+prompt('name?'));
$('popup').onclick=()=>{const w=window.open('/blank');say('popup '+(w?'opened':'blocked'))}; $('close').onclick=()=>window.close();
$('push').onclick=()=>{history.pushState({},'','/pushed?token=abc');document.title='Pushed'};
addEventListener('keydown',e=>{log.push((e.ctrlKey?'C-':'')+(e.shiftKey?'S-':'')+(e.altKey?'A-':'')+e.key);$('keys').textContent=log.slice(-8).join(' ')});
for(const k of ['click','dblclick','contextmenu','auxclick'])$('mouse').addEventListener(k,e=>{if(k=='contextmenu')e.preventDefault();$('mouse').textContent+=k+e.button+(e.shiftKey?'S':'')+' '});
$('mouse').textContent='mouse:';</script>"""
SIMPLE = "<!doctype html><meta charset=utf-8><title>{0}</title><h1>{0}</h1><button>Greet</button>"
STORE = """<!doctype html><title>Store</title><h1>Store</h1><p id=o></p><script>
const had=document.cookie+'|'+(localStorage.k||''); document.cookie='k=v';localStorage.k='v';document.getElementById('o').textContent='had['+had+']'</script>"""
COMMANDS = {"navigate", "viewport", "click", "type", "press", "fill", "clear", "screenshot", "find", "text", "expect", "wait"}


def png(path):
    """Size and pixel reader of an 8-bit RGB(A) PNG."""
    data = pathlib.Path(path).read_bytes()
    at, idat, head = 8, b"", None
    while at < len(data):
        length, kind = struct.unpack(">I4s", data[at:at + 8])
        chunk = data[at + 8:at + 8 + length]
        head = struct.unpack(">IIBB", chunk[:10]) if kind == b"IHDR" else head
        idat += chunk if kind == b"IDAT" else b""
        at += 12 + length
    width, height, _, color = head
    size = {2: 3, 6: 4}[color]
    raw, stride, rows, last = zlib.decompress(idat), width * size, [], bytearray(width * size)
    for y in range(height):
        kind, row = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for x in range(stride):
            a, b, c = (row[x - size] if x >= size else 0), last[x], (last[x - size] if x >= size else 0)
            if kind == 1:
                row[x] = (row[x] + a) & 255
            elif kind == 2:
                row[x] = (row[x] + b) & 255
            elif kind == 3:
                row[x] = (row[x] + (a + b) // 2) & 255
            elif kind == 4:
                p = a + b - c
                row[x] = (row[x] + min((abs(p - a), 0, a), (abs(p - b), 1, b), (abs(p - c), 2, c))[2]) & 255
        rows.append(row)
        last = row
    return (width, height), lambda x, y: (tuple(rows[y][x * size:x * size + size]) + (255,))[:4]


def processes(root):
    """pid -> command of every process with an environment of this session, the daemon aside."""
    found = {}
    for proc in pathlib.Path("/proc").iterdir():
        try:
            if proc.name.isdigit() and str(root).encode() in (proc / "environ").read_bytes():
                name = (proc / "cmdline").read_bytes().split(b"\0")[0].decode(errors="replace")
                if "firefox" in name:
                    found[int(proc.name)] = name
        except OSError:
            continue
    return found


def parent(pid):
    return int(pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[1])


def tree(pid, table):
    return [pid] + [p for child in table if parent_or(child) == pid for p in tree(child, table)]


def parent_or(pid):
    try:
        return parent(pid)
    except OSError:
        return None


def kind_of(pid):
    """What Firefox started this process for (`tab`, `rdd`, `forkserver`...): its last argument."""
    return pathlib.Path(f"/proc/{pid}/cmdline").read_bytes().replace(b"\0", b" ").split()[-1].decode()


def pss(pids):
    total = 0
    for pid in pids:
        try:
            for line in pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    total += int(line.split()[1])
        except OSError:
            pass
    return total / 1024


RUNTIME = None


def body(session, results):
    check = results.check
    executor = session.binary.parent / "nautaz-firefox-executor"
    if not executor.is_file():
        raise SystemExit(f"build it first: {executor}")
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "NAUTAZ_ENGINE"):
        os.environ.pop(name, None)
    ini = dict(line.split("=", 1) for line in (RUNTIME / "firefox/application.ini").read_text().splitlines() if "=" in line)
    files = lambda: {str(p): (p.stat().st_size, p.stat().st_mtime_ns) for p in (RUNTIME / "firefox").rglob("*")}  # noqa: E731
    untouched = files()
    has_chromium = b"libcef" in subprocess.run(["ldd", str(session.binary)], capture_output=True, env=session.env(display=False), check=False).stdout
    extra = {"NAUTAZ_FIREFOX_EXECUTOR": str(executor), "NAUTAZ_FIREFOX_RUNTIME": str(RUNTIME)}
    release = threading.Event()

    def slow(*_):
        release.wait(20)
        return 204, {"Connection": "close"}, ""

    other = Fixture({"/": SIMPLE.format("Other origin")})
    fixture = Fixture({
        "/": FORM, "/next": SIMPLE.format("Next"), "/blank": SIMPLE.format("Blank"), "/store": STORE, "/slow": slow,
        "/redirect": lambda *_: (302, {"Location": "/next"}, ""), "/204": lambda *_: (204, {}, ""),
        "/auth": lambda *_: (401, {"WWW-Authenticate": 'Basic realm="x"', "Content-Type": "text/html"}, SIMPLE.format("Denied")),
        "/file": lambda *_: (200, {"Content-Disposition": "attachment; filename=x.bin", "Content-Type": "application/octet-stream"}, "abc"),
        "/frame": f"<!doctype html><title>Frames</title><h1>Top</h1><iframe src='{other.base}/'></iframe><iframe src='/next'></iframe>",
        "/loadalert": SIMPLE.format("Alert") + "<script>alert(1);confirm(2);document.title='After'</script>",
        "/unload": SIMPLE.format("Unload") + "<script>onbeforeunload=e=>{e.preventDefault();return 'x'}</script>",
        "/loop": SIMPLE.format("Loop") + "<script>document.querySelector('button').onclick=()=>{for(;;);}</script>",
    })
    # Firefox leaves the page it was waiting for: not worth a trace.
    fixture.server.handle_error = lambda *_: None
    work = session.root / "tmp"
    folders = lambda: [p for p in work.iterdir() if p.name.startswith("nautaz-executor-")]  # noqa: E731

    def serve(name, *args, env=None):
        daemon = Daemon(session, name, extra_args=("--headless", *args), extra_env={**extra, **(env or {})})
        return daemon, daemon.ready()

    def on(daemon, engine="firefox", **more):
        return daemon.call("space.create", {"engine": engine, "viewport": {"width": 800, "height": 600}, **more})

    def role(kind, name):
        return {"role": kind, "name": name}

    def settled(daemon, space, phase="loaded", timeout=15):
        return wait_until(lambda: (lambda s: s if s["phase"] == phase else None)(daemon.status(space)), timeout)

    daemon, ready = serve("a")
    if not check("serve starts with Firefox registered", ready, daemon.stderr_path.read_text()):
        return

    # --- F03, F05: what it is ------------------------------------------------------------------------
    engines = {engine["name"]: engine for engine in daemon.call("capabilities")["engines"]}
    check("capabilities lists Firefox with its version and build",
          (engines["firefox"]["version"], engines["firefox"]["build"], engines["firefox"]["execution"]) == (ini["Version"], ini["BuildID"], "executor"), engines["firefox"])
    verified = {name for name, state in engines["firefox"]["commands"].items() if state == "verified"}
    unsupported = {name for name, state in engines["firefox"]["commands"].items() if state == "unsupported"}
    check("every command this file exercises is verified, none is left unknown",
          COMMANDS <= verified and not (COMMANDS & unsupported) and "unknown" not in engines["firefox"]["commands"].values(), sorted(verified))
    made = on(daemon)
    space = made["space"]
    check("the space says engine, version and build", (made["engine"], made["engineVersion"], made["engineBuild"]) == ("firefox", ini["Version"], ini["BuildID"]), made)

    def call(method, **params):
        return daemon.call(method, {"space": space, **params})

    def fails(method, **params):
        return daemon.call(method, {"space": space, **params}, ok=False)

    def says(text, name="status", **more):
        ok, answer = daemon.try_call("expect", {"space": space, "assert": {"kind": "text", "locator": {"role": name}, "text": text}, **more})
        return ok or print("     ", json.dumps(answer)[:300])

    def content(selector):
        return call("text", scope=selector)["text"]

    # --- navigation -------------------------------------------------------------------------------------
    status = daemon.goto(space, fixture.base + "/")
    check("navigate loads and gives title and address", status["title"] == "Form" and status["url"] == fixture.base + "/" and status["engine"] == "firefox", status)
    agent = fixture.requests[0]["headers"]["User-Agent"]
    check("the page was asked for by Firefox itself", f"Firefox/{ini['Version'].split('.')[0]}." in agent, agent)
    call("navigate", url=fixture.base + "/redirect")
    status = settled(daemon, space)
    check("a redirect ends at its target", status and status["url"].endswith("/next") and wait_until(lambda: daemon.status(space)["title"] == "Next", 3), status)
    for name, url, said in (("a closed port", "http://127.0.0.1:9/", "deniedPortAccess"), ("a name that does not exist", "http://nowhere.invalid/", "dnsNotFound"),
                            ("an empty answer (204)", fixture.base + "/204", "NS_BINDING_ABORTED"), ("a download", fixture.base + "/file", "downloads are refused")):
        ok, answer = daemon.try_call("navigate", {"space": space, "url": url})
        status = settled(daemon, space, "failed")
        check(f"{name} is a failed load with its reason", status and said in json.dumps(status.get("error")), (ok, answer, status or daemon.status(space)))
    daemon.goto(space, fixture.base + "/auth")
    check("a page behind HTTP authentication is shown as refused, not waited for", says("Denied", "heading"))
    daemon.goto(space, fixture.base + "/unload")
    call("click", locator=role("button", "Greet"))
    check("a page that asks before leaving does not hold the next one", daemon.goto(space, fixture.base + "/")["title"] == "Form")

    # --- find, input, wait, expect ------------------------------------------------------------------------
    found = call("find", locator=role("button", "Greet"))
    check("find gives one ref with its box", len(found["matches"]) == 1 and found["matches"][0]["ref"], found)
    typed = "Ñandú Pérez 😀👩‍👩‍👧 «œ»"
    call("fill", ref=call("find", locator=role("textbox", "Name"))["matches"][0]["ref"], text=typed)
    call("click", ref=found["matches"][0]["ref"])
    check("fill with accents and emoji, then a trusted click", says(f"Hello, {typed}"))
    call("click", locator=role("textbox", "Name"))
    call("press", key="Ctrl+A")
    call("press", key="Backspace")
    call("type", text="abc")
    call("press", key="Shift+Home")
    call("type", text="Z")
    call("press", key="Home")
    call("press", key="Shift+a")
    call("press", key="End")
    call("press", key="1")
    check("press: chords, editing keys and characters", daemon.try_call("expect", {"space": space, "assert": {"kind": "value", "locator": role("textbox", "Name"), "value": "AZ1"}})[0],
          content("#keys"))
    check("the page sees the keys as pressed", content("#keys").split()[-2:] == ["End", "1"] and "S-A" in content("#keys"), content("#keys"))
    call("clear", ref=call("find", locator=role("textbox", "Name"))["matches"][0]["ref"])
    check("clear empties the field", daemon.try_call("expect", {"space": space, "assert": {"kind": "value", "locator": role("textbox", "Name"), "value": ""}})[0])
    call("click", locator=role("textbox", "Notes"))
    call("type", text="one")
    call("press", key="Enter")
    call("type", text="two")
    check("Enter writes a line in a textarea", daemon.try_call("expect", {"space": space, "assert": {"kind": "value", "locator": role("textbox", "Notes"), "value": "one\ntwo"}})[0])
    mouse = {"selector": "#mouse"}
    for more in ({}, {"button": "right"}, {"button": "middle"}, {"clickCount": 2}, {"modifiers": {"shift": True}}):
        call("click", locator=mouse, **more)
    check("buttons, double click and modifiers", content("#mouse").split(":")[1].split() ==
          ["click0", "contextmenu2", "auxclick2", "auxclick1", "click0", "click0", "dblclick0", "click0S"], content("#mouse"))
    for _ in range(12):
        call("press", key="Tab")
    call("click", locator=role("textbox", "Name"))
    call("type", text="back")
    check("input reaches the page after Tab left it", daemon.try_call("expect", {"space": space, "assert": {"kind": "value", "locator": role("textbox", "Name"), "value": "back"}})[0])
    for part in ("áb😀 ", "abcd "):
        long = part * (10_000 // len(part.encode()))
        started = time.monotonic()
        call("fill", ref=call("find", locator=role("textbox", "Notes"))["matches"][0]["ref"], text=long)
        print(f"     fill of {len(long)} characters: {time.monotonic() - started:.2f} s")
        call("click", locator=role("button", "Size"))
        check(f"the longest text arrives whole and in order ({len(long)} characters)", says(f"size {len(long.encode('utf-16-le')) // 2} true"), content("#out"))
    call("click", locator=role("button", "Later"))
    call("wait", condition={"kind": "text", "text": "done later"}, timeoutMs=5000)
    check("wait sees what comes later", says("done later"))
    error = fails("wait", condition={"kind": "text", "text": "never"}, timeoutMs=300)
    check("wait gives up on time", error["code"] == "WAIT_TIMEOUT", error)
    error = daemon.call("expect", {"space": space, "assert": {"kind": "text", "locator": {"role": "status"}, "text": "no"}, "timeoutMs": 200}, ok=False)
    check("a failed expect says what it saw", error["code"] == "EXPECT_FAILED" and "done later" in json.dumps(error), error)
    text = call("text")["text"]
    check("text reads the page", "Ready" in text and "Greet" in text, text)
    secret = "s3cret-Valüe"
    call("fill", ref=call("find", locator={"selector": "#pass"})["matches"][0]["ref"], text=secret)
    check("a typed password never comes back", secret not in json.dumps([call("text"), daemon.status(space), daemon.call("activity", {"space": space})], ensure_ascii=False))

    # --- the same document, another address ---------------------------------------------------------------------
    ref = call("find", locator=role("button", "Greet"))["matches"][0]["ref"]
    before = daemon.status(space)
    call("click", locator=role("link", "Part"))
    check("a fragment changes the address and keeps the refs", wait_until(lambda: daemon.status(space)["url"].endswith("/#part"), 3) and daemon.try_call("click", {"space": space, "ref": ref})[0]
          and daemon.status(space)["phase"] == "loaded", daemon.status(space))
    call("navigate", url=fixture.base + "/#other")
    status = settled(daemon, space)
    check("navigate to a fragment ends loaded, without a new document", status and status["url"].endswith("/#other") and daemon.try_call("click", {"space": space, "ref": ref})[0], status)
    call("click", locator=role("link", "Push"))
    check("history.pushState changes address and title", wait_until(lambda: "/pushed" in daemon.status(space)["url"] and daemon.status(space)["title"] == "Pushed", 3), daemon.status(space))
    check("a secret of an address is not shown", "abc" not in daemon.status(space)["url"], daemon.status(space)["url"])
    check("something navigated", before["navigationId"] != daemon.status(space)["navigationId"])
    call("click", locator=role("link", "Next"))
    check("a link of the page navigates", wait_until(lambda: daemon.status(space)["title"] == "Next", 5), daemon.status(space))
    error = fails("click", ref=ref)
    check("a ref of the previous document is stale", error["code"] == "STALE_REFERENCE", error)
    daemon.goto(space, fixture.base + "/")
    check("and stays stale when the address comes back", fails("click", ref=ref)["code"] == "STALE_REFERENCE")
    wrong = []
    for turn in range(15):
        call("navigate", url=fixture.base + ("/next" if turn % 2 else "/blank"))
        ok, answer = daemon.try_call("expect", {"space": space, "assert": {"kind": "text", "locator": {"role": "heading"}, "text": "Next" if turn % 2 else "Blank"}, "timeoutMs": 5000})
        wrong += [] if ok else [answer]
    check("asking right after navigate never answers from the old page", not wrong, wrong)

    # --- dialogs, tabs, frames --------------------------------------------------------------------------------------
    daemon.goto(space, fixture.base + "/")
    call("click", locator=role("button", "Alert"))
    check("alert is dismissed and the page goes on", says("after alert"))
    call("click", locator=role("button", "Confirm"))
    check("confirm and prompt are dismissed", says("confirm false null"))
    status = daemon.goto(space, fixture.base + "/loadalert")
    check("dialogs while loading do not hold the page", wait_until(lambda: daemon.status(space)["title"] == "After", 3), status)
    daemon.goto(space, fixture.base + "/")
    spaces = len(daemon.call("space.list"))
    call("click", locator=role("button", "Popup"))
    call("click", locator=role("link", "Tab"))
    call("click", locator=role("button", "Count"))
    check("a popup and a new tab are closed; the page keeps working", says("count 1") and daemon.status(space)["title"] == "Form" and len(daemon.call("space.list")) == spaces)
    call("press", key="x")
    check("and it keeps the keyboard", content("#keys").endswith("x"), content("#keys"))
    status = daemon.goto(space, fixture.base + "/frame")
    check("frames do not speak for the page", (status["title"], status["url"]) == ("Frames", fixture.base + "/frame"), status)

    # --- pictures ----------------------------------------------------------------------------------------------------
    daemon.goto(space, fixture.base + "/")
    shot = call("screenshot")
    size, pixel = png(shot["path"])
    check("screenshot: exact size and real pixels", size == (800, 600) and pixel(0, 0) == pixel(49, 39) == RED and pixel(50, 39) == pixel(799, 599) == BLUE,
          (size, pixel(0, 0), pixel(50, 39), pixel(799, 599)))
    for width, height in ((390, 844), (1919, 1081)):
        call("viewport", viewport={"width": width, "height": height})
        size, pixel = png(call("screenshot")["path"])
        check(f"viewport {width}x{height} is what is painted", size == (width, height) and pixel(width - 1, height - 1) == BLUE, size)
    call("viewport", viewport={"width": 800, "height": 600})
    visual = {"kind": "screenshot", "baseline": "ff-home"}
    call("expect", **{"assert": {**visual, "updateBaseline": True}})
    ok, answer = daemon.try_call("expect", {"space": space, "assert": visual})
    check("a visual baseline matches itself", ok, answer)
    call("click", locator=role("button", "Count"))
    error = daemon.call("expect", {"space": space, "assert": {**visual, "maxDiffRatio": 0}, "timeoutMs": 300}, ok=False)
    check("and fails when the page changed", error["code"] == "EXPECT_FAILED", error)

    # --- refused -------------------------------------------------------------------------------------------------------
    before = daemon.status(space)
    for method, params in (("snapshot", {}), ("reload", {}), ("back", {}), ("pdf", {}), ("evaluate", {"expression": "1"}), ("screenshot", {"mode": "fullPage"}),
                           ("evidence", {"action": "start"}), ("record", {"action": "start"})):
        error = fails(method, **params)
        check(f"{method} is refused by name", error["code"] == "ENGINE_CAPABILITY_UNSUPPORTED" and error["engine"] == "firefox", error)
    for method, params in (("login", {"credential": "x"}), ("cookies", {"action": "import", "domains": ["example.com"]}), ("state", {"action": "load", "name": "x"}),
                           ("storage", {"action": "list"})):
        error = fails(method, **params)
        check(f"{method} is refused as sensitive", error["code"] == "ENGINE_CAPABILITY_UNSUPPORTED" and error.get("sensitiveData") is True, error)
    daemon.call("profiles", {"action": "create", "name": "qa"})
    check("a QA profile is refused", daemon.call("space.create", {"engine": "firefox", "profile": "qa"}, ok=False)["code"] == "ENGINE_CAPABILITY_UNSUPPORTED")
    check("nothing refused touched the page", daemon.status(space)["navigationId"] == before["navigationId"])

    # --- isolation, and Chromium at the same time -------------------------------------------------------------------------
    second = on(daemon, name="second")["space"]
    for one in (space, second, space):
        daemon.goto(one, fixture.base + "/store")
    seen = [daemon.call("text", {"space": one, "scope": "#o"})["text"] for one in (space, second)]
    check("cookies and localStorage stay in their space", seen == ["had[k=v|v]", "had[|]"], seen)
    everyone = [space, second]
    if has_chromium:
        third = on(daemon, "chromium")["space"]
        daemon.goto(third, fixture.base + "/store")
        check("Chromium works next to them, with its own storage", daemon.call("text", {"space": third, "scope": "#o"})["text"] == "had[|]"
              and daemon.status(third)["engine"] == "chromium")
        daemon.call("expect", {"space": third, "assert": {"kind": "screenshot", "baseline": "cr-home", "updateBaseline": True}})
        error = daemon.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "cr-home"}, "timeoutMs": 100}, ok=False)
        check("a baseline of Chromium is not compared with Firefox", error["code"] == "EXPECT_BASELINE_ENGINE_MISMATCH", error)
        everyone.append(third)
    else:
        results.gap("Chromium at the same time", "this binary has no CEF")

    # --- the runner -----------------------------------------------------------------------------------------------------
    feature = session.root / "f.feature"
    feature.write_text(f'Feature: Firefox\n  Scenario: Greets\n    Given the fixture app at "/"\n    When I click the button "Count"\n')
    done = subprocess.run([str(session.binary), "gherkin", str(feature), "--engine", "firefox", "--base-url", fixture.base, "--socket", str(daemon.socket_path),
                           "--json-report", str(session.root / "r.json")], capture_output=True, text=True, timeout=90, env={**session.env(display=False), **extra}, check=False)
    report = json.loads((session.root / "r.json").read_text()) if done.returncode == 0 else {}
    check("gherkin --engine firefox passes and names the build", report and report["scenarios"][0]["engine"]["build"] == ini["BuildID"], done.stdout + done.stderr)

    # --- cancellation ----------------------------------------------------------------------------------------------------------
    def in_background(method, params):
        answer = {}
        thread = threading.Thread(target=lambda: answer.update(daemon.raw(method, params, timeout=60)))
        thread.start()
        return thread, answer

    call("navigate", url=fixture.base + "/slow")
    thread, answer = in_background("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 20000})
    time.sleep(0.5)
    others = all(daemon.try_call("find", {"space": one, "locator": {"role": "heading"}})[0] for one in everyone[1:])
    started = time.monotonic()
    call("cancel")
    thread.join(10)
    took = time.monotonic() - started
    check("cancel ends the wait for a slow page", answer.get("ok") is False and answer["error"]["code"] == "CANCELLED" and took < 1, (took, answer))
    check("the others answered meanwhile", others)
    check("the space goes on after it", daemon.goto(space, fixture.base + "/")["title"] == "Form")
    release.set()
    daemon.goto(space, fixture.base + "/loop")
    thread, answer = in_background("click", {"space": space, "locator": role("button", "Greet")})
    time.sleep(1)
    check("a page in an endless loop holds only its space", thread.is_alive() and all(daemon.try_call("find", {"space": one, "locator": {"role": "heading"}})[0] for one in everyone[1:]))
    started = time.monotonic()
    call("cancel")
    thread.join(10)
    check("cancel ends the click", answer.get("ok") is False and time.monotonic() - started < 3, (time.monotonic() - started, answer))
    print("      after the loop:", json.dumps(daemon.raw("find", {"space": space, "locator": {"role": "heading"}}, timeout=60))[:200])
    daemon.call("space.close", {"space": space})
    everyone.remove(space)

    # --- deaths -------------------------------------------------------------------------------------------------------------------
    def executor_of(count):
        table = processes(session.root)
        found = [pid for pid, name in table.items() if name.endswith("nautaz-firefox-executor")]
        return found if len(found) == count else None

    check("a closed space leaves nothing", wait_until(lambda: executor_of(1) and len(folders()) == 1, 5), processes(session.root))
    keep = executor_of(1)
    for victim, expected in (("Firefox", "ENGINE_WORKER_EXITED"), ("the executor", "ENGINE_WORKER_EXITED"), ("the page process", None), ("the page closes itself", "ENGINE_WORKER_EXITED")):
        dying = on(daemon)["space"]
        daemon.goto(dying, fixture.base + "/")
        table = processes(session.root)
        own = [pid for pid in executor_of(2) if pid not in keep][0]
        browser = [pid for pid in table if parent_or(pid) == own][0]
        if victim == "Firefox":
            os.kill(browser, signal.SIGKILL)
        elif victim == "the executor":
            os.kill(own, signal.SIGKILL)
        elif victim == "the page process":
            pages = [pid for pid in tree(browser, table)[1:] if kind_of(pid) == "tab"]
            for pid in pages:
                os.kill(pid, signal.SIGKILL)
        else:
            daemon.try_call("click", {"space": dying, "locator": role("button", "Close")})
            if daemon.status(dying)["phase"] != "crashed":
                check("window.close() does not close the page of the space", daemon.try_call("find", {"space": dying, "locator": role("button", "Greet")})[0])
                daemon.call("space.close", {"space": dying})
                continue
        check(f"{victim} dies: the space says so", wait_until(lambda: daemon.status(dying)["phase"] == "crashed", 5), daemon.status(dying))
        ok, error = daemon.try_call("find", {"space": dying, "locator": role("button", "Greet")})
        check(f"{victim} dies: the next command fails at once", not ok and (expected is None or error["code"] == expected), error)
        if victim == "the page process":
            check("navigate brings a new page process", daemon.goto(dying, fixture.base + "/")["title"] == "Form" and
                  daemon.try_call("click", {"space": dying, "locator": role("button", "Greet")})[0])
        check(f"{victim} dies: the others go on", all(daemon.try_call("find", {"space": one, "locator": {"role": "heading"}})[0] for one in everyone))
        daemon.call("space.close", {"space": dying})
        check(f"{victim} dies: nothing is left of it", wait_until(lambda: executor_of(1) == keep and len(folders()) == 1 and len(processes(session.root)) == len(tree(keep[0], processes(session.root))), 5),
              processes(session.root))

    # --- nobody else gets in, nothing goes out ----------------------------------------------------------------------------------------
    table = processes(session.root)
    family = tree(keep[0], table)
    environ = pathlib.Path(f"/proc/{family[1]}/environ").read_bytes()
    check("Firefox gets neither our library folder nor our connection", b"LD_LIBRARY_PATH=" not in environ and b"NAUTAZ" not in environ and b"SANDBOX" not in environ, environ)
    pages = [pid for pid in family if kind_of(pid) == "tab"]
    seccomp = {pid: "Seccomp:\t2" in pathlib.Path(f"/proc/{pid}/status").read_text() for pid in pages}
    check("its page processes run inside its sandbox", pages and all(seccomp.values()), seccomp)
    inodes = set()
    for pid in family:
        for fd in pathlib.Path(f"/proc/{pid}/fd").iterdir():
            try:
                target = os.readlink(fd)
            except OSError:
                continue
            if target.startswith("socket:["):
                inodes.add(target[8:-1])
    rows = [line.split() for name in ("tcp", "tcp6") for line in pathlib.Path(f"/proc/net/{name}").read_text().splitlines()[1:]]
    own = [(row[1], row[2], row[3]) for row in rows if row[9] in inodes]
    away = [row for row in own if not (row[0].startswith("0100007F") and row[1].split(":")[0] in ("0100007F", "00000000"))]
    listening = [row for row in own if row[2] == "0A"]
    check("Firefox only listens on loopback and talks to nobody else", len(listening) == 1 and not away, own)
    port = int(listening[0][0].split(":")[1], 16)
    with socket.create_connection(("127.0.0.1", port), 3) as stream:
        stream.settimeout(3)
        stream.sendall(f"GET /session HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {fixture.base}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        refused = stream.recv(200)
    check("a web page cannot open the BiDi port", b" 101 " not in refused, refused)

    # --- the end ----------------------------------------------------------------------------------------------------------------------------
    on(daemon)
    started = time.monotonic()
    daemon.shutdown()
    print(f"     shutdown with two Firefox: {time.monotonic() - started:.2f} s")
    check("shutdown leaves no process and no folder", wait_until(lambda: not processes(session.root) and not folders(), 5), (processes(session.root), folders()))
    daemon, _ = serve("kill")
    daemon.goto(on(daemon)["space"], fixture.base + "/")
    daemon.process.send_signal(signal.SIGKILL)
    daemon.process.wait(10)
    check("SIGKILL of Nautaz leaves no process", wait_until(lambda: not processes(session.root), 5), processes(session.root))
    daemon, _ = serve("m")
    first = [on(daemon)["space"]]
    check("the next service removes the folder of the killed one", len(folders()) == 1, folders())
    daemon.call("space.close", {"space": first[0]})
    bad = session.root / "empty" / "firefox"
    bad.mkdir(parents=True)
    (bad / "application.ini").write_text("[App]\nVersion=1\nBuildID=2\n")
    broken, _ = serve("broken", env={"NAUTAZ_FIREFOX_RUNTIME": str(bad.parent)})
    error = broken.call("space.create", {"engine": "firefox"}, ok=False)
    check("a runtime without Firefox does not open a space", error["code"] in ("ENGINE_START_FAILED", "ENGINE_WORKER_EXITED"), error)
    broken.shutdown()
    check("the files of Firefox are as they were", files() == untouched)

    # --- numbers ------------------------------------------------------------------------------------------------------------------------------
    starts, loads, memory = [], [], []
    for _ in range(5):
        started = time.monotonic()
        one = on(daemon)["space"]
        starts.append(time.monotonic() - started)
        started = time.monotonic()
        daemon.call("navigate", {"space": one, "url": fixture.base + "/"})
        daemon.call("wait", {"space": one, "condition": {"kind": "text", "text": "Ready"}, "timeoutMs": 9000})
        loads.append(time.monotonic() - started)
        time.sleep(3)
        table = processes(session.root)
        memory.append((pss(table), len(table)))
        daemon.call("space.close", {"space": one})
        wait_until(lambda: not processes(session.root), 5)
    print(f"     space.create: median {statistics.median(starts):.2f} s, max {max(starts):.2f} s; first page {statistics.median(loads):.2f} s")
    print(f"     one space, 3 s after its page: PSS median {statistics.median(m for m, _ in memory):.0f} MiB in {memory[-1][1]} processes")
    two = [on(daemon)["space"] for _ in range(2)]
    for one in two:
        daemon.goto(one, fixture.base + "/")
    time.sleep(3)
    print(f"     two spaces: PSS {pss(processes(session.root)):.0f} MiB")
    probes, shots = [], []
    for _ in range(30):
        started = time.monotonic()
        daemon.call("find", {"space": two[0], "locator": role("button", "Greet")})
        probes.append((time.monotonic() - started) * 1000)
        started = time.monotonic()
        daemon.call("screenshot", {"space": two[0]})
        shots.append((time.monotonic() - started) * 1000)
    print(f"     find: median {statistics.median(probes):.1f} ms; screenshot 800x600: median {statistics.median(shots):.1f} ms (debug build)")
    daemon.shutdown()
    check("nothing is left at the end", wait_until(lambda: not processes(session.root) and not folders(), 5), (processes(session.root), folders()))
    fixture.close()
    other.close()


if __name__ == "__main__":
    if len(sys.argv) < 3 or not (pathlib.Path(sys.argv[2]) / "firefox" / "firefox").is_file():
        raise SystemExit(__doc__)
    RUNTIME = pathlib.Path(sys.argv.pop(2)).resolve()
    run_gate("firefox047", body)
