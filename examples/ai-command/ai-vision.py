#!/usr/bin/env python3
"""Sample OpenAI-compatible vision-LLM command for pdf2epub-rs --ai-command.

Usage:
    ai-vision.py IMAGE OUT [--page N]
    ai-vision.py --image IMAGE --out OUT [--page N]

Environment:
    AI_API_KEY   required API key (sent as a Bearer token)
    AI_BASE_URL  OpenAI-compatible base URL (default: https://api.openai.com/v1)
    AI_API_URL   full chat-completions endpoint URL; overrides AI_BASE_URL
    AI_MODEL     model name (default: gpt-4o-mini)

Stdlib only, no network access until invoked with an image and API key.
"""

import argparse
import base64
import json
import os
import sys
import urllib.error
import urllib.request

DEFAULT_BASE_URL = "https://api.openai.com/v1"
DEFAULT_MODEL = "gpt-4o-mini"
REQUEST_TIMEOUT_SECONDS = 60

MIME_BY_EXTENSION = {
    ".png": "image/png",
    ".jpg": "image/jpeg",
    ".jpeg": "image/jpeg",
    ".webp": "image/webp",
    ".gif": "image/gif",
}


def parse_args(argv):
    parser = argparse.ArgumentParser(
        prog="ai-vision.py",
        description=(
            "Transcribe a page image with an OpenAI-compatible vision model and "
            "write Markdown to OUT for pdf2epub-rs --ai-command."
        ),
        epilog=(
            "Environment: AI_API_KEY (required), AI_BASE_URL "
            f"(default {DEFAULT_BASE_URL}), AI_API_URL (full endpoint override), "
            f"AI_MODEL (default {DEFAULT_MODEL})."
        ),
    )
    parser.add_argument("image_pos", nargs="?", metavar="IMAGE", help="page image path (e.g. {image})")
    parser.add_argument("out_pos", nargs="?", metavar="OUT", help="Markdown output path (e.g. {out})")
    parser.add_argument("--image", dest="image_opt", metavar="PATH", help="page image path (alternative to positional IMAGE)")
    parser.add_argument("--out", dest="out_opt", metavar="PATH", help="Markdown output path (alternative to positional OUT)")
    parser.add_argument("--page", type=int, default=None, metavar="N", help="optional 1-based page number hint")
    args = parser.parse_args(argv)
    args.image = args.image_opt if args.image_opt is not None else args.image_pos
    args.out = args.out_opt if args.out_opt is not None else args.out_pos
    if not args.image or not args.out:
        parser.error("IMAGE and OUT are required (positional or --image/--out)")
    return args


def build_prompt(page):
    lines = [
        "Transcribe this document page image faithfully as Markdown only.",
        "Use # headings, paragraphs, lists, > blockquotes, and Markdown pipe tables where they apply.",
        "Preserve the page's reading order, do not summarize, and do not add commentary.",
        "Return only the page's Markdown transcription, without a code fence around the whole answer.",
    ]
    if page is not None:
        lines.append(f"This is page {page}.")
    return " ".join(lines)


def image_to_data_uri(path):
    extension = os.path.splitext(path)[1].lower()
    mime = MIME_BY_EXTENSION.get(extension, "image/png")
    with open(path, "rb") as image_file:
        encoded = base64.b64encode(image_file.read()).decode("ascii")
    return f"data:{mime};base64,{encoded}"


def endpoint_from_env():
    api_url = os.environ.get("AI_API_URL", "").strip()
    if api_url:
        return api_url
    base_url = os.environ.get("AI_BASE_URL", "").strip() or DEFAULT_BASE_URL
    return base_url.rstrip("/") + "/chat/completions"


def content_to_text(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        pieces = []
        for part in content:
            if isinstance(part, str):
                pieces.append(part)
            elif isinstance(part, dict) and isinstance(part.get("text"), str):
                pieces.append(part["text"])
        return "".join(pieces)
    return None


def strip_outer_code_fence(text):
    stripped = text.strip()
    if not stripped.startswith("```"):
        return stripped
    newline = stripped.find("\n")
    if newline == -1:
        return stripped
    header = stripped[:newline].strip().lower()
    if header not in ("```", "```markdown", "```md"):
        return stripped
    body = stripped[newline + 1:].rstrip()
    if not body.endswith("```"):
        return stripped
    return body[:-3].rstrip()


def fail(message, code=1):
    print(f"ai-vision.py: {message}", file=sys.stderr)
    return code


def main(argv=None):
    args = parse_args(argv)

    api_key = os.environ.get("AI_API_KEY", "").strip()
    if not api_key:
        return fail("AI_API_KEY is not set; export a key for the vision API", 2)

    try:
        data_uri = image_to_data_uri(args.image)
    except OSError as exc:
        return fail(f"cannot read image {args.image}: {exc}", 2)

    model = os.environ.get("AI_MODEL", "").strip() or DEFAULT_MODEL
    endpoint = endpoint_from_env()
    payload = {
        "model": model,
        "messages": [
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": build_prompt(args.page)},
                    {"type": "image_url", "image_url": {"url": data_uri}},
                ],
            }
        ],
        "temperature": 0,
    }
    request = urllib.request.Request(
        endpoint,
        data=json.dumps(payload).encode("utf-8"),
        method="POST",
        headers={
            "Authorization": f"Bearer {api_key}",
            "Content-Type": "application/json",
            "Accept": "application/json",
        },
    )

    try:
        with urllib.request.urlopen(request, timeout=REQUEST_TIMEOUT_SECONDS) as response:
            raw_response = response.read()
    except urllib.error.HTTPError as exc:
        detail = exc.read().decode("utf-8", "replace")[:500]
        return fail(f"vision API returned HTTP {exc.code}: {detail}")
    except (urllib.error.URLError, OSError, ValueError) as exc:
        reason = getattr(exc, "reason", exc)
        return fail(f"vision API request to {endpoint} failed: {reason}")

    try:
        decoded = json.loads(raw_response.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        return fail(f"vision API returned invalid JSON: {exc}")

    try:
        content = decoded["choices"][0]["message"]["content"]
    except (KeyError, IndexError, TypeError):
        snippet = raw_response.decode("utf-8", "replace")[:200]
        return fail(f"vision API response missing choices[0].message.content: {snippet}")

    text = content_to_text(content)
    if text is None:
        return fail("vision API response content was not text or a list of text parts")
    markdown = strip_outer_code_fence(text)
    if not markdown.strip():
        return fail("vision API returned empty Markdown content")

    try:
        parent = os.path.dirname(args.out)
        if parent:
            os.makedirs(parent, exist_ok=True)
        with open(args.out, "w", encoding="utf-8") as out_file:
            out_file.write(markdown.rstrip() + "\n")
    except OSError as exc:
        return fail(f"cannot write output {args.out}: {exc}")

    return 0


if __name__ == "__main__":
    sys.exit(main())
