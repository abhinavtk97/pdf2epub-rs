# Sample AI / OCR commands for `--ai-command`

`pdf2epub-rs` keeps its deterministic text-layer path free of OCR and AI. For pages with
no usable text layer you can plug in your own command with `--ai-command` (or pick a
built-in template with `--ai-backend`). This directory contains two runnable samples:

| Sample | What it does | External requirements |
|---|---|---|
| [`tesseract-ocr.sh`](tesseract-ocr.sh) | Offline OCR of the rendered page PNG with Tesseract | `bash`, `tesseract` |
| [`ai-vision.py`](ai-vision.py) | Sends the rendered page PNG to an OpenAI-compatible vision chat model | `python3` (stdlib only), an API key for a vision model |

See the [main README](../../README.md) for install, PDFium setup, and CLI options.

## The `--ai-command` contract

`--ai-command` takes a command template string. For each page selected by `--ai-fallback`
(`never`, `auto` — the default — for pages with fewer than 40 non-whitespace text chars
after header/footer removal, or `always`), the template placeholders are expanded and the
result is run through `sh -c` in a fresh per-page temporary directory (`{dir}`) under the
system temp directory (`pdf2epub-rs-ai-<pid>-<page>`), which is removed after the page is
processed:

| Placeholder | Value |
|---|---|
| `{pdf}` | temp single-page PDF extracted from the input |
| `{out}` | path where the command should write Markdown |
| `{outdir}` | temp output directory (searched recursively for a `.md` file) |
| `{dir}` | temp working directory used for the command |
| `{image}` | rendered page PNG at `--fallback-dpi` |
| `{page}` | 1-based page number |

A fallback only actually runs when `--ai-command` or `--ai-backend` is supplied. With
neither configured, `--ai-fallback auto` calls nothing and textless pages are rendered as
page images deterministically. If both are supplied, a non-empty `--ai-command` takes
precedence over `--ai-backend`.

Output precedence: Markdown written to `{out}` if non-empty, otherwise the first `.md`
found under `{outdir}`, otherwise the command's stdout. A non-zero exit status with usable
output still uses that output. If the command fails to start, exits non-zero with no
output, or produces empty output, the converter records a warning (including the exit code
and a stderr excerpt where available) and falls back to its deterministic handling
(textless pages are embedded as page images). Output that parses to no blocks is ignored
and deterministic handling is used as well. The command's stdout is ignored when `{out}`
or `{outdir}` already holds usable output; write diagnostics to stderr.

The Markdown returned by the command is parsed as a small subset:

- `#` through `######` headings (a space is required after the `#`s)
- paragraphs, with `**bold**` inline spans (unmatched `**` stays literal)
- `> ` blockquotes (consecutive `> ` lines are merged into one blockquote)
- fenced code blocks (``` fences; a language tag is ignored)
- `![alt](relative-path)` images (the path is resolved relative to the Markdown
  file's directory, or the temp working directory for `{out}` and stdout output). Images
  are copied into the output `images/` directory as `p<page>-ai-img[-N].<ext>` (`.jpeg`
  becomes `.jpg`), deduped by content hash; a missing image file adds a warning and is
  skipped.

Lists and Markdown tables are not rebuilt as dedicated blocks on this path; list items
and table rows are emitted as paragraph text.

### Security note

The command template is executed by `sh -c` inside a temp directory. Only pass trusted
command strings, and do not splice untrusted input into the template. Be careful with
shell quoting around placeholders: quote them in your template if `TMPDIR` or the paths
can contain spaces (for example `"{image}" "{out}"`). Because the working directory is
the temp directory, use an absolute script path such as `"$PWD/examples/ai-command/..."`
expanded by your outer shell, not a path relative to the conversion cwd.

**Windows note:** commands always run via `sh -c`, so AI fallback on Windows needs a POSIX
`sh` (for example Git Bash/MSYS2) on `PATH`, and the external command/script must be
runnable from it. Without `sh`, the command fails to start, becomes a warning, and
deterministic fallback is used.

## Built-in backends

`--ai-backend` provides two built-in templates (both still require external tools):

- `--ai-backend tesseract` runs `tesseract {image} stdout` (needs `tesseract` and `sh` on
  `PATH`).
- `--ai-backend marker` runs an external marker-pipeline checkout's `main.py` on `{pdf}`:

  ```text
  "<PDF2EPUB_PYTHON>" "<PDF2EPUB_REPO_ROOT>/main.py" "{pdf}" "{outdir}" --skip-epub
  ```

  `PDF2EPUB_PYTHON` defaults to `python3`; `PDF2EPUB_REPO_ROOT` defaults to `.`. Because
  the command runs in the per-page temp directory, set `PDF2EPUB_REPO_ROOT` to the
  absolute path of your marker checkout. This needs a Python environment with
  marker-pdf/PyTorch and its models; it is heavy and meant for scanned/complex pages, not
  the fast path.

Tesseract and marker are external tools, not bundled dependencies.

## Tesseract OCR sample

`tesseract-ocr.sh IMAGE OUT [PAGE]` checks that `tesseract` is on `PATH`, verifies the
image exists, and runs `tesseract "$image" stdout` into `OUT`. Set `TESSERACT_LANG` to
add a language option such as `-l eng` (one argument, for example `eng+deu`); when it is
unset or empty no `-l` flag is added.

From the repository root:

```bash
pdf2epub-rs scan.pdf out \
  --ai-command "\"$PWD/examples/ai-command/tesseract-ocr.sh\" {image} {out} {page}"
```

Optional language selection:

```bash
TESSERACT_LANG=eng pdf2epub-rs scan.pdf out \
  --ai-command "\"$PWD/examples/ai-command/tesseract-ocr.sh\" {image} {out} {page}"
```

If `tesseract` is missing, the script prints a clear error to stderr and exits non-zero;
the converter records a warning and keeps its deterministic fallback page image. The
built-in `--ai-backend tesseract` template (`tesseract {image} stdout`) remains available
for simple one-command use.

## OpenAI-compatible vision model sample

`ai-vision.py` sends the rendered page PNG as a base64 `data:image/png;base64,...` URL to
a chat-completions endpoint and writes the returned Markdown to `OUT`. The CLI accepts
either positional or named arguments:

```text
ai-vision.py IMAGE OUT [--page N]
ai-vision.py --image IMAGE --out OUT [--page N]
```

Environment variables:

| Variable | Required | Meaning |
|---|---|---|
| `AI_API_KEY` | yes | Bearer token for the API; missing key exits non-zero with a stderr message |
| `AI_BASE_URL` | no | Base URL, default `https://api.openai.com/v1`; `/chat/completions` is appended |
| `AI_API_URL` | no | Full endpoint URL; overrides `AI_BASE_URL` when set |
| `AI_MODEL` | no | Model name, default `gpt-4o-mini` |

The request uses `temperature: 0` and asks for a faithful Markdown-only transcription of
the page (headings, paragraphs, lists, blockquotes, Markdown tables) in reading order,
with no commentary and no code fence around the whole answer. An outer
```` ``` ```` / ```` ```markdown ```` / ```` ```md ```` fence around the whole answer is
stripped if present. The request has a 60-second timeout. Network errors, HTTP failures,
and malformed responses print a clear stderr message and exit non-zero. Stdout stays quiet
on success.

From the repository root:

```bash
AI_API_KEY=sk-... AI_MODEL=gpt-4o-mini \
pdf2epub-rs scan.pdf out --ai-fallback always \
  --ai-command "python3 \"$PWD/examples/ai-command/ai-vision.py\" --image {image} --out {out} --page {page}"
```

The positional form also works:

```bash
AI_API_KEY=sk-... AI_MODEL=gpt-4o-mini \
pdf2epub-rs scan.pdf out --ai-fallback always \
  --ai-command "python3 \"$PWD/examples/ai-command/ai-vision.py\" {image} {out} --page {page}"
```

To point at a self-hosted or alternative OpenAI-compatible endpoint, set
`AI_BASE_URL=http://localhost:8000/v1` or set `AI_API_URL` to the complete
`.../chat/completions` URL. The script uses only the Python standard library and makes
no network request unless it is invoked by you with a valid image and API key.
