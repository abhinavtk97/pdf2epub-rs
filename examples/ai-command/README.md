# Sample AI / OCR commands for `--ai-command`

`pdf2epub-rs` keeps its deterministic text-layer path free of OCR and AI. For pages with
no usable text layer you can plug in your own command with `--ai-command` (or pick a
built-in template with `--ai-backend`). This directory contains two runnable samples:

| Sample | What it does | External requirements |
|---|---|---|
| [`tesseract-ocr.sh`](tesseract-ocr.sh) | Offline OCR of the rendered page PNG with Tesseract | `bash`, `tesseract` |
| [`ai-vision.py`](ai-vision.py) | Sends the rendered page PNG to an OpenAI-compatible vision chat model | `python3` (stdlib only), an API key for a vision model |

## The `--ai-command` contract

`--ai-command` takes a command template string. For each page selected by `--ai-fallback`
(`never`, `auto` for pages with fewer than 40 non-whitespace text chars after
header/footer removal, or `always`), the template placeholders are expanded and the
result is run through `sh -c` in a temporary directory (`{dir}`):

| Placeholder | Value |
|---|---|
| `{pdf}` | temp single-page PDF extracted from the input |
| `{out}` | path where the command should write Markdown |
| `{outdir}` | temp output directory (searched recursively for a `.md` file) |
| `{dir}` | temp working directory used for the command |
| `{image}` | rendered page PNG at `--fallback-dpi` |
| `{page}` | 1-based page number |

Output precedence: Markdown written to `{out}` if non-empty, otherwise the first `.md`
found under `{outdir}`, otherwise the command's stdout. If the command exits non-zero and
writes no output, the converter records a warning and falls back to its deterministic
handling (textless pages are embedded as page images). The command's stdout is ignored
when `{out}` or `{outdir}` already holds output; write diagnostics to stderr.

The Markdown returned by the command is parsed as a small subset:

- `#` through `######` headings
- paragraphs, with `**bold**` inline spans
- `> ` blockquotes
- fenced code blocks
- `![alt](relative-path)` images (the path is resolved relative to the Markdown
  file's directory, or the temp working directory for `{out}` and stdout output)

Lists and Markdown tables are not rebuilt as dedicated blocks on this path; list items
and table rows are emitted as paragraph text.

### Security note

The command template is executed by `sh -c` inside a temp directory. Only pass trusted
command strings, and do not splice untrusted input into the template. Be careful with
shell quoting around placeholders: quote them in your template if `TMPDIR` or the paths
can contain spaces (for example `"{image}" "{out}"`). Because the working directory is
the temp directory, use an absolute script path such as `"$PWD/examples/ai-command/..."`
expanded by your outer shell, not a path relative to the conversion cwd.

## Tesseract OCR sample

`tesseract-ocr.sh IMAGE OUT [PAGE]` checks that `tesseract` is on `PATH`, verifies the
image exists, and runs `tesseract "$image" stdout` into `OUT`. Set `TESSERACT_LANG` to
add a language option such as `-l eng`; when it is unset or empty no `-l` flag is added.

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
with no commentary and no code fence around the whole answer. Network errors, HTTP
failures, and malformed responses print a clear stderr message and exit non-zero. Stdout
stays quiet on success.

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
