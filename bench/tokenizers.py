"""Pluggable tokenizers for the benchmark. Characters are never used as tokens.

Backends:
- `tiktoken:o200k_base` (alias `tiktoken`): OpenAI's o200k_base BPE. A PROXY tokenizer, not
  Claude's. Images are not tokenized; they get the documented ESTIMATE below.
- `anthropic-count-tokens`: the official `POST /v1/messages/count_tokens` endpoint, called
  with stdlib `urllib` ONLY when `ANTHROPIC_API_KEY` is set. Text and PNG images are counted
  by the API (minus a fixed one-message baseline). Model: `NAUTAZ_BENCH_ANTHROPIC_MODEL`
  (default `claude-opus-5-5`).

Raw bytes are always reported next to tokens, as bytes only.

Image estimate (`image_tokens_estimate`): Anthropic's published approximation for vision
input, tokens ~= (width * height) / 750, after the image is scaled down so that its long edge
is <= 1568 px and its area is <= ~1.15 MP. It is an ESTIMATE, labelled as such in the output.
"""
import base64
import hashlib
import json
import math
import os
import urllib.error
import urllib.request

IMAGE_MAX_EDGE = 1568
IMAGE_MAX_PIXELS = 1_150_000
IMAGE_PIXELS_PER_TOKEN = 750


def image_tokens_estimate(width, height):
    """Documented estimate for one image; returns (tokens, scaled_w, scaled_h)."""
    if width <= 0 or height <= 0:
        return 0, 0, 0
    scale = min(1.0, IMAGE_MAX_EDGE / max(width, height), math.sqrt(IMAGE_MAX_PIXELS / (width * height)))
    w, h = int(width * scale), int(height * scale)
    return math.ceil(w * h / IMAGE_PIXELS_PER_TOKEN), w, h


class Tokenizer:
    name = "abstract"
    proxy = True
    image_method = "estimate"

    def count_text(self, text):
        raise NotImplementedError

    def count_image(self, png_bytes, width, height):
        return image_tokens_estimate(width, height)[0]

    def describe(self):
        return {"name": self.name, "proxy": self.proxy, "imageMethod": self.image_method}


class TiktokenTokenizer(Tokenizer):
    name = "tiktoken:o200k_base"
    proxy = True
    image_method = "estimate:(w*h)/750 after scaling to <=1568px edge and <=1.15MP"

    def __init__(self):
        import tiktoken

        self.encoding = tiktoken.get_encoding("o200k_base")
        self.version = getattr(tiktoken, "__version__", "unknown")

    def count_text(self, text):
        return len(self.encoding.encode(text, disallowed_special=()))

    def describe(self):
        return {**super().describe(), "tiktokenVersion": self.version}


class AnthropicCountTokens(Tokenizer):
    """Official count_tokens endpoint. Each item is counted as one user message; the count of
    a one-character message is subtracted so per-item framing is not attributed to the item."""

    name = "anthropic-count-tokens"
    proxy = False
    image_method = "anthropic-count-tokens (base64 PNG)"
    endpoint = "https://api.anthropic.com/v1/messages/count_tokens"

    def __init__(self):
        self.key = os.environ.get("ANTHROPIC_API_KEY")
        if not self.key:
            raise RuntimeError("ANTHROPIC_API_KEY is not set; anthropic-count-tokens is skipped")
        self.model = os.environ.get("NAUTAZ_BENCH_ANTHROPIC_MODEL", "claude-opus-5-5")
        self.cache = {}
        self.baseline = self._count([{"type": "text", "text": "."}])

    def _count(self, content):
        key = hashlib.sha256(json.dumps(content, sort_keys=True).encode()).hexdigest()
        if key in self.cache:
            return self.cache[key]
        body = json.dumps({"model": self.model, "messages": [{"role": "user", "content": content}]}).encode()
        request = urllib.request.Request(
            self.endpoint,
            data=body,
            method="POST",
            headers={
                "x-api-key": self.key,
                "anthropic-version": "2023-06-01",
                "content-type": "application/json",
            },
        )
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                value = json.loads(response.read())["input_tokens"]
        except urllib.error.HTTPError as error:
            raise RuntimeError(f"count_tokens HTTP {error.code}: {error.read()[:300]!r}") from None
        self.cache[key] = value
        return value

    def count_text(self, text):
        if not text:
            return 0
        return max(0, self._count([{"type": "text", "text": text}]) - self.baseline)

    def count_image(self, png_bytes, width, height):
        data = base64.b64encode(png_bytes).decode()
        content = [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}}]
        return max(0, self._count(content) - self.baseline)

    def describe(self):
        return {**super().describe(), "model": self.model}


def make_tokenizer(spec):
    if spec in ("tiktoken", "tiktoken:o200k_base"):
        return TiktokenTokenizer()
    if spec == "anthropic-count-tokens":
        return AnthropicCountTokens()
    raise SystemExit(f"unknown tokenizer {spec!r}; use tiktoken or anthropic-count-tokens")
