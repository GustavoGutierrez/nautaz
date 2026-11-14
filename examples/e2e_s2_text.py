#!/usr/bin/env python3
"""Content reading (`text`, `html`, `meta`) and the wrapped-inline hit-test, with real CEF
and local fixtures only.

- `text`: a long article read in full across several pages via `cursor`, Markdown structure
  (headings, lists, tables, links), `exclude`, the hidden-text rule, same-origin iframe and
  open shadow DOM, value-based secret redaction, scope by ref, a stale ref, typed errors.
- `html`: a selector block (outer/inner), `all` with several matches, `strip`
  scripts/styles/attributes, a long block paged with `cursor`, password values never
  present, `NO_MATCH`, a stale ref, open shadow roots as `<template shadowrootmode>`.
- `meta`: a rich head (title, description, canonical, OG, Twitter, two JSON-LD blocks with
  one invalid, hreflang without x-default, robots noindex, `X-Robots-Tag`, two h1, images
  without alt, a csrf meta) asserting every section and issue code.
- Wrapped link: a link over two lines whose bounding-box centre falls between the lines.
  Clicking that centre by coordinates misses the link; click/hover/touch by ref hit it.

Runs headless without any window (`serve --headless` when DISPLAY is unset); never pass
--xephyr.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2_text.py $PWD/target/debug/nautaz
"""
import json
import os

from gate_common import Daemon, Fixture, find_node, run_gate, wait_until

SECRET = "Tr0ub4dor-e2e-SECRET"
WORDS = "alfa bravo charlie delta echo foxtrot golf hotel india juliett kilo lima mike".split()


def paragraph(i):
    return " ".join(WORDS[(i + k) % len(WORDS)] for k in range(40)) + f" [P{i:03d}]"


PARAS = "\n".join(f"<p>{paragraph(i)}<sup class=\"reference\">[{i}]</sup></p>" for i in range(240))
ARTICLE = f"""<!doctype html><html lang="en"><meta charset="utf-8"><title>Article</title>
<style>.hidden{{display:none}} .invisible{{visibility:hidden}}</style>
<main id="content">
<h1>Article Title</h1>
<span class="mw-editsection">[edit]</span>
<p>Intro about <a href="/wiki/Turing?lang=en">Turing</a> and more.<br>Second line.</p>
<section id="sec1" aria-label="Section one"><h2>Section 1</h2>
<ul><li>item one</li><li>item two<ul><li>nested item</li></ul></li></ul>
<table><tr><th>Year</th><th>Event</th></tr><tr><td>1936</td><td>Paper</td></tr></table>
<pre>code  line
  indented</pre>
<div class="hidden">HIDDEN_TEXT</div><p>Visible <span class="invisible">INVISIBLE_TEXT</span> end.</p>
<input id="q" value="INPUTVAL_SHOULD_NOT_APPEAR"><textarea id="ta">TEXTAREA_SHOULD_NOT_APPEAR</textarea>
</section>
<section id="sec2" aria-label="Section two"><h2>Section 2</h2>
<p>SECTION_TWO_MARKER only here.</p>
</section>
<div id="host"></div>
<iframe id="inner" src="/inner" style="width:300px;height:80px"></iframe>
<section id="long">{PARAS}</section>
<p>END_MARKER</p>
</main>
<form id="login"><label>Password <input id="pw" type="password" name="password" value="prefilled-pw-value"></label>
<p id="echo">echo</p></form>
<script>
document.getElementById('host').attachShadow({{mode:'open'}}).innerHTML = '<p>SHADOW_TEXT</p><slot></slot>';
const pw = document.getElementById('pw');
pw.addEventListener('input', () => {{
  document.getElementById('echo').textContent = 'You typed ' + pw.value;
  pw.setAttribute('value', pw.value);
}});
</script>"""

INNER = """<!doctype html><meta charset="utf-8"><p>FRAME_TEXT</p>"""

BLOCKS = """<!doctype html><meta charset="utf-8"><title>Blocks</title>
<div id="box" class="card" data-track="123" style="color:red" onclick="void 0">
  <!-- a comment -->
  <script>window.x = 1 < 2;</script><style>.card{color:blue}</style>
  <h3 title="t">Box &amp; title</h3><a href="/next?token=abc123secret&x=1" rel="nofollow">next</a>
  <svg width="10" height="10"><circle r="4"></circle></svg>
</div>
<ul><li class="item">one</li><li class="item">two</li><li class="item">three</li></ul>
<form id="f"><input id="pw2" type="password" value="markup-secret-value"><input id="name" name="name" value="Ada"></form>
<x-card id="sh"></x-card>
<div id="big">""" + "".join(f"<span data-i=\"{i}\">row {i} text</span>" for i in range(3000)) + """</div>
<script>document.getElementById('sh').attachShadow({mode:'open'}).innerHTML = '<b>in shadow</b>';</script>"""

JSONLD_OK = json.dumps({"@context": "https://schema.org", "@type": "Article", "headline": "Rich",
                        "url": "https://shop.test/p?session=abcdef"})
SEO = f"""<!doctype html><html lang="es"><head><meta charset="utf-8">
<title>{"A very long product title that keeps going past sixty characters easily"}</title>
<meta name="description" content="Short description.">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex, max-snippet:50">
<meta name="csrf-token" content="csrf-SECRET-value-42">
<meta property="og:title" content="Rich OG">
<meta property="og:image" content="https://cdn.test/a.png">
<meta property="og:image" content="https://cdn.test/b.png">
<meta name="twitter:card" content="summary_large_image">
<link rel="canonical" href="https://other.example/rich">
<link rel="alternate" hreflang="es" href="/seo">
<link rel="alternate" hreflang="en" href="/en/seo">
<link rel="icon" href="/favicon.ico">
<script type="application/ld+json">{JSONLD_OK}</script>
<script type="application/ld+json">{{ "@type": "Broken", </script>
</head><body>
<h1>First</h1><h1>Second</h1><h3>Skipped</h3>
<img src="/a.png"><img src="/b.png" loading="lazy"><img src="/c.png" alt="ok">
</body></html>"""


def seo_page(_handler, _query):
    return 200, {"Content-Type": "text/html; charset=utf-8", "X-Robots-Tag": "noarchive"}, SEO


WRAP = """<!doctype html><meta charset="utf-8"><title>Wrap</title>
<style>body{margin:20px;font:16px sans-serif} p{width:320px;line-height:44px}</style>
<p id="para">Some words before the link start <a id="wrap" href="/landing">wrapped link spanning two lines</a> and the rest of the paragraph.</p>
<script>
const a = document.getElementById('wrap');
a.addEventListener('mouseenter', () => fetch('/report?tag=hover&value=wrap'));
</script>"""
LANDING = """<!doctype html><meta charset="utf-8"><title>Landing</title><p>landed</p>"""


def body(session, r):
    fx = Fixture({"/article": ARTICLE, "/inner": INNER, "/blocks": BLOCKS, "/seo": seo_page,
                  "/wrap": WRAP, "/landing": LANDING})
    headless = not os.environ.get("DISPLAY")
    d = Daemon(session, extra_args=("--headless",) if headless else ())
    assert d.ready(), d.stderr_path.read_text()
    try:
        space = d.create_space(1000, 700)
        d.goto(space, fx.base + "/article")
        wait_until(lambda: "FRAME_TEXT" in d.call("text", {"space": space})["text"], 5)

        # --- text: full article across pages ------------------------------------------
        cursor, pages, joined = 0, [], ""
        while len(pages) < 40:
            page = d.call("text", {"space": space, "scope": "#content", "maxChars": 5000, "cursor": cursor})
            pages.append(page)
            joined += page["text"]
            if page["nextCursor"] is None:
                break
            cursor = page["nextCursor"]
        total = pages[0]["totalChars"]
        r.check("text: long article spans several pages", len(pages) >= 4, len(pages))
        r.check("text: every page <= maxChars and nextCursor null at the end",
                all(len(p["text"]) <= 5000 for p in pages) and pages[-1]["nextCursor"] is None, [len(p["text"]) for p in pages])
        r.check("text: concatenated pages == totalChars and cover first..last",
                len(joined) == total and "Article Title" in joined and "[P000]" in joined and "[P239]" in joined
                and "END_MARKER" in joined, (len(joined), total))
        r.check("text: truncated true until the last page", all(p["truncated"] for p in pages[:-1]) and not pages[-1]["truncated"])
        r.check("text: result carries navigationId/revision/scope/format",
                all(k in pages[0] for k in ("navigationId", "revision")) and pages[0]["scope"] == "#content" and pages[0]["format"] == "plain", pages[0].keys())
        again = d.call("text", {"space": space, "scope": "#content", "maxChars": 5000})
        r.check("text: deterministic (same document, same output)", again["text"] == pages[0]["text"] and again["totalChars"] == total)
        past = d.call("text", {"space": space, "cursor": 10_000_000}, ok=False)
        r.check("text: cursor past the end is INVALID_ARGUMENT", past["code"] == "INVALID_ARGUMENT", past)

        # --- text: markdown structure ---------------------------------------------------
        md = d.call("text", {"space": space, "scope": "#content", "format": "markdown", "maxChars": 100000})
        t = md["text"]
        r.check("markdown: headings", t.startswith("# Article Title") and "\n## Section 1\n" in t, t[:200])
        r.check("markdown: lists with nesting", "- item one\n- item two\n  - nested item" in t, t[t.find("- item"):][:120])
        r.check("markdown: table rows with header separator", "| Year | Event |\n| --- | --- |\n| 1936 | Paper |" in t)
        r.check("markdown: pre block fenced", "```\ncode  line\n  indented\n```" in t)
        r.check("markdown: paragraphs separated by blank lines; br kept", "Intro about Turing and more.\nSecond line.\n\n" in t)
        r.check("markdown: links plain text by default", "[Turing](" not in t)
        linked = d.call("text", {"space": space, "scope": "#content", "format": "markdown", "links": True, "maxChars": 2000})
        r.check("markdown: links:true gives [text](href)", f"[Turing]({fx.base}/wiki/Turing?lang=en)" in linked["text"], linked["text"][:300])
        bad = d.call("text", {"space": space, "links": True}, ok=False)
        r.check("text: links without markdown is INVALID_ARGUMENT", bad["code"] == "INVALID_ARGUMENT", bad)

        # --- text: exclude, hidden, frames ------------------------------------------------
        r.check("text: references present without exclude", "[7]" in md["text"] and "[edit]" in md["text"])
        ex = d.call("text", {"space": space, "scope": "#content", "maxChars": 100000, "exclude": [".reference", ".mw-editsection"]})
        r.check("text: exclude removes .reference and .mw-editsection", "[7]" not in ex["text"] and "[edit]" not in ex["text"] and "[P007]" in ex["text"])
        r.check("text: hidden (display:none / visibility:hidden) skipped by default",
                "HIDDEN_TEXT" not in md["text"] and "INVISIBLE_TEXT" not in md["text"] and "Visible end." in md["text"])
        shown = d.call("text", {"space": space, "scope": "#sec1", "includeHidden": True})
        r.check("text: includeHidden reads hidden text", "HIDDEN_TEXT" in shown["text"] and "INVISIBLE_TEXT" in shown["text"], shown["text"])
        r.check("text: form control values never read",
                "INPUTVAL" not in md["text"] and "TEXTAREA_SHOULD" not in md["text"] and "prefilled-pw" not in md["text"])
        r.check("text: same-origin iframe and open shadow DOM included", "FRAME_TEXT" in md["text"] and "SHADOW_TEXT" in md["text"])
        flat = d.call("text", {"space": space, "scope": "#content", "frames": False, "maxChars": 100000})
        r.check("text: frames:false reads only the light DOM", "FRAME_TEXT" not in flat["text"] and "SHADOW_TEXT" not in flat["text"])
        nomatch = d.call("text", {"space": space, "scope": "#missing"}, ok=False)
        invalid = d.call("text", {"space": space, "scope": "##"}, ok=False)
        r.check("text: NO_MATCH and INVALID_SELECTOR are typed", nomatch["code"] == "NO_MATCH" and invalid["code"] == "INVALID_SELECTOR", (nomatch, invalid))

        # --- text: scope by ref, secret redaction, stale ref --------------------------------
        snap = d.call("snapshot", {"space": space, "limit": 50})
        sec2 = find_node(snap, path="section#sec2")
        pw = find_node(d.call("snapshot", {"space": space, "scope": "#login"}), path="input#pw")
        r.check("snapshot exposes the section and password refs", sec2 is not None and pw is not None, [n["path"] for n in snap["nodes"]][:40])
        by_ref = d.call("text", {"space": space, "ref": sec2["ref"], "revision": snap["revision"]})
        r.check("text: scope by ref reads only that element",
                "SECTION_TWO_MARKER" in by_ref["text"] and "Section 1" not in by_ref["text"] and by_ref["scope"] == "ref:" + sec2["ref"], by_ref)
        d.call("fill", {"space": space, "ref": pw["ref"], "text": SECRET})
        echoed = d.call("text", {"space": space, "scope": "#login"})
        r.check("text: a value typed into a sensitive field is redacted", SECRET not in json.dumps(echoed) and "You typed [redacted]" in echoed["text"], echoed)
        form_html = d.call("html", {"space": space, "selector": "#login"})
        r.check("html: password value (attribute and typed) never present",
                SECRET not in json.dumps(form_html) and "prefilled-pw-value" not in form_html["html"] and 'type="password"' in form_html["html"], form_html["html"])

        # --- html on the blocks fixture ------------------------------------------------------
        d.goto(space, fx.base + "/blocks")
        outer = d.call("html", {"space": space, "selector": "#box"})
        inner = d.call("html", {"space": space, "selector": "#box", "mode": "inner"})
        r.check("html: outer includes the element", outer["html"].startswith('<div id="box" class="card"') and outer["html"].endswith("</div>"), outer["html"][:120])
        r.check("html: inner excludes the element", not inner["html"].lstrip().startswith("<div") and "<h3" in inner["html"], inner["html"][:120])
        r.check("html: result fields", outer["matchCount"] == 1 and outer["selector"] == "#box" and "navigationId" in outer and "revision" in outer and outer["nextCursor"] is None)
        r.check("html: sensitive query values in URLs redacted", "abc123secret" not in outer["html"] and "token=[redacted]" in outer["html"], outer["html"])
        stripped = d.call("html", {"space": space, "selector": "#box", "strip": ["scripts", "styles", "attributes", "comments", "svg"]})
        h = stripped["html"]
        r.check("html: strip scripts/styles/comments/svg", "<script" not in h and "<style" not in h and "<!--" not in h and "<svg" not in h, h)
        r.check("html: strip attributes keeps the allowlist only",
                'id="box" class="card"' in h and "data-track" not in h and "style=" not in h and "onclick" not in h and "rel=" not in h and 'title="t"' in h, h)
        pretty = d.call("html", {"space": space, "selector": "ul", "pretty": True})
        r.check("html: pretty indents deterministically", pretty["html"] == '<ul>\n  <li class="item">\n    one\n  </li>\n  <li class="item">\n    two\n  </li>\n  <li class="item">\n    three\n  </li>\n</ul>', pretty["html"])
        items = []
        index = 0
        while index is not None and len(items) < 5:
            got = d.call("html", {"space": space, "selector": "li.item", "all": True, "index": index})
            items.append(got)
            index = got["nextIndex"]
        r.check("html: all returns each match with an index",
                [i["index"] for i in items] == [0, 1, 2] and all(i["matchCount"] == 3 for i in items)
                and [i["html"] for i in items] == ['<li class="item">one</li>', '<li class="item">two</li>', '<li class="item">three</li>'], items)
        form = d.call("html", {"space": space, "selector": "#f"})
        r.check("html: markup password value dropped, plain field kept",
                "markup-secret-value" not in form["html"] and 'value="Ada"' in form["html"] and form["redactedFields"] >= 1, form["html"])
        shadow = d.call("html", {"space": space, "selector": "#sh"})
        r.check("html: open shadow root as <template shadowrootmode=open>", '<template shadowrootmode="open"><b>in shadow</b></template>' in shadow["html"], shadow["html"])
        cursor, chunks = 0, []
        while len(chunks) < 50:
            got = d.call("html", {"space": space, "selector": "#big", "maxChars": 20000, "cursor": cursor})
            chunks.append(got)
            if got["nextCursor"] is None:
                break
            cursor = got["nextCursor"]
        joined_html = "".join(c["html"] for c in chunks)
        r.check("html: long block paged via cursor reassembles exactly",
                len(chunks) >= 3 and len(joined_html) == chunks[0]["totalChars"] and joined_html.endswith('row 2999 text</span></div>'), (len(chunks), len(joined_html)))
        missing = d.call("html", {"space": space, "selector": "#missing"}, ok=False)
        r.check("html: NO_MATCH typed", missing["code"] == "NO_MATCH", missing)
        snap = d.call("snapshot", {"space": space, "limit": 500})
        heading = find_node(snap, tag="h3")
        by_ref = d.call("html", {"space": space, "ref": heading["ref"]})
        r.check("html: by ref", by_ref["html"] == '<h3 title="t">Box &amp; title</h3>' and by_ref["selector"] == "ref:" + heading["ref"], by_ref)
        d.goto(space, fx.base + "/blocks")
        stale = d.call("html", {"space": space, "ref": heading["ref"]}, ok=False)
        stale_text = d.call("text", {"space": space, "ref": sec2["ref"]}, ok=False)
        r.check("html/text: stale ref after navigation is STALE_REFERENCE",
                stale["code"] == "STALE_REFERENCE" and stale_text["code"] == "STALE_REFERENCE", (stale, stale_text))

        # --- meta -------------------------------------------------------------------------------
        d.goto(space, fx.base + "/seo")
        meta = d.call("meta", {"space": space})
        codes = [i["code"] for i in meta["issues"]]
        expected = ["TITLE_TOO_LONG", "MULTIPLE_H1", "SKIPPED_HEADING_LEVEL", "CANONICAL_CROSS_ORIGIN", "NOINDEX",
                    "IMAGES_WITHOUT_ALT", "INVALID_JSONLD", "HREFLANG_NO_X_DEFAULT"]
        r.check("meta: issue codes", codes == expected, codes)
        b = meta["basic"]
        r.check("meta: basic section", b["lang"] == "es" and b["title"].startswith("A very long") and b["canonical"] == "https://other.example/rich"
                and b["description"] == "Short description." and b["charset"] == "UTF-8" and b["doctype"] == "html"
                and b["finalURL"] == fx.base + "/seo" and b["navigationId"] >= 1 and b["viewport"].startswith("width="), b)
        dumped = json.dumps(meta)
        r.check("meta: csrf meta redacted, URL secrets redacted", "csrf-SECRET" not in dumped and "abcdef" not in dumped
                and any(m.get("name") == "csrf-token" and m.get("redacted") for m in meta["meta"]["items"]), meta["meta"]["items"])
        r.check("meta: og and twitter", meta["og"]["og:title"] == "Rich OG" and meta["og"]["og:image"] == ["https://cdn.test/a.png", "https://cdn.test/b.png"]
                and meta["twitter"]["twitter:card"] == "summary_large_image", (meta["og"], meta["twitter"]))
        j = meta["jsonld"]
        r.check("meta: jsonld parsed per block, one invalid", j["count"] == 2 and j["invalid"] == 1 and j["types"] == ["Article"]
                and j["blocks"][0]["ok"] and not j["blocks"][1]["ok"] and j["blocks"][1]["error"], j)
        rb = meta["robots"]
        r.check("meta: robots meta + X-Robots-Tag", rb["effective"].get("noindex") and rb["effective"].get("noarchive")
                and rb["directives"][0]["flags"] == {"noindex": True, "maxSnippet": 50} and rb["xRobotsTag"]["flags"] == {"noarchive": True}, rb)
        hd = meta["headings"]
        r.check("meta: headings outline and counters", hd["h1Count"] == 2 and [x["level"] for x in hd["outline"]] == [1, 1, 3]
                and hd["skippedLevels"] == [{"index": 2, "from": 1, "to": 3}], hd)
        im = meta["images"]
        r.check("meta: images", im["count"] == 3 and im["withoutAlt"] == 2 and im["loading"]["lazy"] == 1 and len(im["withoutAltList"]) == 2, im)
        hl = meta["hreflang"]
        r.check("meta: hreflang hints", hl["total"] == 2 and hl["missingXDefault"] and hl["selfReference"]
                and [a["href"] for a in hl["alternates"]] == [fx.base + "/seo", fx.base + "/en/seo"], hl)
        links = meta["links"]["items"]
        r.check("meta: links", [l["rel"] for l in links] == ["canonical", "alternate", "alternate", "icon"], links)
        r.check("meta: head is opt-in", "head" not in meta)
        only = d.call("meta", {"space": space, "sections": ["head"], "limit": 3})
        r.check("meta: sections select; head lists elements without script bodies",
                set(only) >= {"head", "issues"} and "basic" not in only and only["head"]["total"] > 3 and len(only["head"]["items"]) == 3
                and only["head"]["items"][0]["tag"] == "meta", only)
        bad_meta = d.call("meta", {"space": space, "limit": 501}, ok=False)
        r.check("meta: limit validated", bad_meta["code"] == "INVALID_ARGUMENT", bad_meta)

        # --- plan + evidence -------------------------------------------------------------------
        d.call("evidence", {"space": space, "action": "start"})
        plan = d.call("plan", {"space": space, "steps": [
            {"op": "meta", "sections": ["basic"], "as": "m"},
            {"op": "html", "selector": "title"},
            {"op": "text", "scope": "h1"},
        ]})
        r.check("plan: text/html/meta steps", [s["ok"] for s in plan["steps"]] == [True, True, True]
                and plan["steps"][2]["result"]["text"] == "First", plan["steps"])
        d.call("text", {"space": space, "scope": "title"})
        exported = d.call("evidence", {"space": space, "action": "export"})
        with open(exported["timeline"]) as handle:
            timeline = json.load(handle)
        ops = [e.get("op") for e in timeline.get("entries", []) if e.get("kind") == "command"]
        r.check("evidence: text/html/meta are recorded like other commands",
                {"plan", "meta", "html", "text"} <= set(ops), ops)
        replay = [step.get("op") for step in timeline["reexecution"]["plan"]["steps"]]
        r.check("evidence: read-only content commands are not replayed", not {"meta", "html", "text"} & set(replay), replay)
        d.call("evidence", {"space": space, "action": "stop"})

        # --- wrapped inline link -------------------------------------------------------------
        d.goto(space, fx.base + "/wrap")
        snap = d.call("snapshot", {"space": space})
        link = find_node(snap, path="a#wrap")
        para = find_node(snap, path="p#para")
        rect = link["rect"]
        cx, cy = rect["x"] + rect["width"] // 2, rect["y"] + rect["height"] // 2
        r.check("wrap: the link spans two lines (bounding box taller than one line)", rect["height"] > 50, rect)
        d.call("hover", {"space": space, "x": cx, "y": cy})
        wait_until(lambda: False, 0.4)
        r.check("wrap: the bounding-box centre is NOT on the link (old hit point)", fx.events("hover") == [], fx.events("hover"))
        hovered = d.call("hover", {"space": space, "ref": link["ref"], "revision": snap["revision"]})
        print("wrap evidence: bbox", rect, "hover-by-ref target.fragment", hovered["target"].get("fragment"), flush=True)
        r.check("wrap: hover by ref hits a line fragment", wait_until(lambda: fx.events("hover"), 5) and hovered["target"]["fragment"]["count"] == 2, hovered)
        clicked = d.call("click", {"space": space, "ref": link["ref"]})
        landed = wait_until(lambda: (lambda s: s if s["url"].endswith("/landing") and s["phase"] == "loaded" else None)(d.status(space)), 10)
        r.check("wrap: click by ref navigates (no TARGET_OBSCURED)", landed is not None and clicked["target"]["tag"] == "a", clicked)
        d.goto(space, fx.base + "/wrap")
        snap = d.call("snapshot", {"space": space})
        link = find_node(snap, path="a#wrap")
        tapped = d.call("touch", {"space": space, "gesture": {"kind": "tap", "ref": link["ref"]}})
        landed = wait_until(lambda: (lambda s: s if s["url"].endswith("/landing") else None)(d.status(space)), 10)
        r.check("wrap: touch tap by ref navigates", landed is not None, tapped)
        r.check("wrap: paragraph itself still resolvable", para is not None)
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("text", body)
