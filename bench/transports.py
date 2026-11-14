"""CLI and MCP transports that record the exact bytes entering a model's context.

For every call we keep:
- `request`: the text the model would GENERATE (output tokens).
  CLI: the shell command `nautaz cli <method> '<params-json>'` (the socket flag is added at
  execution time and is not part of the measured bytes; agents use the default socket).
  MCP: the tool call `{"name": <tool>, "arguments": {...}}` as compact JSON.
- `response`: the text the model would READ (input tokens).
  CLI: the stdout line. MCP: `result.content[0].text` (what the host hands to the model).
- `images`: for screenshots, the PNG file the response points to (width/height/bytes). Neither
  transport inlines image bytes; we assume the agent loads the PNG into context as one image.
"""
import json
import pathlib
import subprocess
import time

from gate_common import Mcp


class NotApplicable(Exception):
    """The transport has no equivalent of this daemon command."""


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def shell_quote(text):
    return "'" + text.replace("'", "'\\''") + "'"


class Step:
    __slots__ = ("method", "request", "response", "ok", "error", "images", "ms", "result")

    def __init__(self, method, request, response, ok, error, images, ms, result):
        self.method, self.request, self.response = method, request, response
        self.ok, self.error, self.images, self.ms, self.result = ok, error, images, ms, result

    def as_dict(self):
        return {
            "method": self.method,
            "requestBytes": len(self.request.encode()),
            "responseBytes": len(self.response.encode()),
            "ok": self.ok,
            "error": self.error,
            "images": [{k: v for k, v in image.items() if k != "png"} for image in self.images],
            "ms": round(self.ms, 1),
        }


def _images_for(method, ok, result):
    if not ok or not isinstance(result, dict):
        return []
    shots = []
    if method == "screenshot" and result.get("path"):
        shots.append(result)
    elif method == "act" and isinstance(result.get("screenshot"), dict):
        shots.append(result["screenshot"])
    images = []
    for shot in shots:
        png = pathlib.Path(shot["path"]).read_bytes()
        images.append({"width": shot["width"], "height": shot["height"], "bytes": len(png), "png": png})
    return images


def _error_of(ok, result):
    """Daemon error code, or an in-band plan failure (`ok:true` but the plan did not complete)."""
    if not ok:
        return (result or {}).get("code") or (result or {}).get("error", {}).get("code") or "ERROR"
    if isinstance(result, dict) and "planError" in result and result.get("planError"):
        return "PLAN:" + str(result["planError"].get("code"))
    if isinstance(result, dict) and result.get("failedSteps"):
        return "PLAN:failedSteps"
    return None


class CliTransport:
    name = "cli"

    def __init__(self, daemon):
        self.daemon = daemon

    def fixed_context(self, skill_text, catalog_text):
        return {"skill": skill_text}

    def call(self, method, params):
        body = compact(params)
        request = f"nautaz cli {method} {shell_quote(body)}"
        command = [str(self.daemon.session.binary), "cli", method, body, "--socket", str(self.daemon.socket_path)]
        started = time.monotonic()
        completed = subprocess.run(
            command, capture_output=True, text=True, timeout=90, env=self.daemon.session.env(display=False)
        )
        ms = (time.monotonic() - started) * 1000
        response = completed.stdout.strip()
        reply = json.loads(response.splitlines()[-1]) if response else {"ok": False, "error": {"code": "NO_OUTPUT"}}
        ok = reply.get("ok") is True
        result = reply.get("result") if ok else reply.get("error")
        return Step(method, request, response, ok, _error_of(ok, result), _images_for(method, ok, result), ms, result)

    def close(self):
        pass


OBSERVE = {"snapshot", "wait", "status", "screenshot"}
ACT = {
    "click", "type", "fill", "clear", "press", "select", "hover", "drag", "mouseMove", "wheel",
    "scroll", "scrollTo", "scrollBy", "navigate", "back", "forward", "reload",
}
INSPECT = {"capabilities", "resources", "console", "assets", "metrics"}


class McpTransport:
    name = "mcp"

    def __init__(self, daemon):
        self.mcp = Mcp(daemon)
        listing = self.mcp.rpc("tools/list")
        self.catalog = compact(listing["result"])

    def fixed_context(self, skill_text, catalog_text):
        return {"catalog": self.catalog}

    def map(self, method, params):
        if method in OBSERVE:
            args = dict(params)
            if "min_generation" in args:
                args["minGeneration"] = args.pop("min_generation")
            return "observe", {"action": method, **args}
        if method in ACT:
            return "act", {"action": method, **params}
        if method in INSPECT:
            return "inspect", {"action": method, **params}
        if method == "plan":
            return "run", params
        raise NotApplicable(f"MCP exposes no tool for daemon command {method!r}")

    def call(self, method, params):
        tool, args = self.map(method, params)
        request = compact({"name": tool, "arguments": args})
        started = time.monotonic()
        reply = self.mcp.rpc("tools/call", {"name": tool, "arguments": args})
        ms = (time.monotonic() - started) * 1000
        if "error" in reply:
            text = compact(reply["error"])
            return Step(method, request, text, False, f"JSONRPC:{reply['error'].get('code')}", [], ms, reply["error"])
        content = reply["result"]["content"][0]["text"]
        is_error = bool(reply["result"].get("isError"))
        parsed = json.loads(content)
        ok = not is_error
        result = parsed if ok else parsed.get("error", parsed)
        return Step(method, request, content, ok, _error_of(ok, result), _images_for(method, ok, result), ms, result)

    def close(self):
        self.mcp.close()
