# pdf2epub-rs

Fast, layout-aware, text-layer-first **PDF → EPUB 3 / Markdown** converter written in Rust.

It is designed for born-digital PDFs (books, papers, reports) that have a real embedded
text layer and PDF bookmarks/outline. It reads the PDF with [PDFium] (via `pdfium-render`),
rebuilds reading order, paragraphs and semantic blocks from geometry, and writes a valid
EPUB 3 + clean Markdown in seconds with low memory — no Python, no PyTorch, no AI model
downloads on the normal path.

Scanned or mostly-image pages can optionally be handed to an external OCR/AI command (for
example Tesseract, marker-pdf, or your own script) through the `--ai-fallback` hook.

## Features

- **Outline-driven structure**: nested PDF outline → `nav.xhtml` + `toc.ncx` + headings;
  pages before the first outline entry become a synthetic `Cover` section; shared-page or
  empty outline entries are handled without duplicating content; printed `Contents` pages
  are skipped by default (`--keep-contents` keeps them).
- **Layout / reading order**: multi-column pages (2/3+ columns by whitespace gutters,
  full-width headings spanning columns), sidebars, indentation/leading-based paragraph
  reflow, page-crossing paragraph continuity, rotated pages and CropBox.
- **Typography**: drop-cap merge (`T` + `he garden…` → `The garden…`, including quoted
  drop caps), smaller-font epigraph blockquotes with preserved line breaks, scene breaks
  (`* * *`, `***`, `· · ·`), bold spans, bullet/numbered/nested lists, monospace code
  blocks, font-size heading heuristics, small bottom footnotes.
- **Text cleanup**: NBSP normalization, ligatures (`ﬁ ﬂ ﬀ ﬃ ﬄ`) normalized to ASCII while
  preserving curly quotes/dashes/ellipsis, line-end hyphen joining (hard and soft hyphens),
  XML-safe escaping, UTF-8 / non-Latin script preservation.
- **Headers/footers**: repeated text and page numbers in top/bottom bands are detected per
  section and dropped while near-margin body text is kept.
- **Images and figures**: embedded JPEG/PNG images extracted once and deduped by content
  hash; cover detection with EPUB `cover-image`; vector-only figures/diagrams rendered to
  PNG and placed in reading order; figure/table captions associated where detectable.
- **Tables**: geometric detection of ruled tables → XHTML
  `<table><thead>/<tbody><tr><th>/<td>` with optional `<caption>`, and Markdown pipe
  tables; table cell text is not duplicated as paragraphs; table-like prose is rejected.
- **Formulas/math**: display-formula regions are preserved as cropped PNG figures with
  their text in `alt`/`figcaption`; inline math symbols survive as UTF-8 text.
- **EPUB 3 output**: `mimetype` first and stored, `META-INF/container.xml`,
  `OPS/package.opf`, nested `OPS/nav.xhtml`, `OPS/toc.ncx`, per-section XHTML, extracted /
  rendered images, CSS; cover image with `cover-image` property.
- **Deterministic**: same input → same logical output; no network calls in the core path.

## Prebuilt binaries (GitHub Releases)

Every GitHub Release attaches self-contained archives for the supported targets; PDFium
is bundled inside each archive, so there is nothing else to download:

| Target triple | Runner platform | Archive |
|---|---|---|
| `x86_64-unknown-linux-gnu` | Linux x86_64 | `.tar.gz` |
| `aarch64-apple-darwin` | macOS Apple Silicon | `.tar.gz` |
| `x86_64-apple-darwin` | macOS Intel | `.tar.gz` |
| `x86_64-pc-windows-msvc` | Windows x86_64 | `.zip` |

Archives are named `pdf2epub-rs-v<version>-<target>.tar.gz` (`.zip` on Windows) and contain
one top-level folder with the executable, the matching PDFium library beside it, `README.md`,
`LICENSE`, `LICENSE-PDFIUM`, `LICENSE-PDFIUM-BINARIES`, `THIRD_PARTY_NOTICES.md`, and the
`examples/ai-command/` samples. The release also attaches `SHA256SUMS` covering every archive.

```bash
sha256sum -c SHA256SUMS   # after downloading SHA256SUMS next to the archive
tar -xzf pdf2epub-rs-v0.1.0-alpha.1-x86_64-unknown-linux-gnu.tar.gz
cd pdf2epub-rs-v0.1.0-alpha.1-x86_64-unknown-linux-gnu
./pdf2epub-rs input.pdf output
```

On Windows unzip the archive and run `pdf2epub-rs.exe` from the extracted folder. No
`--pdfium-lib` flag or `scripts/fetch-pdfium.sh` run is needed: the binary finds the PDFium
library in its own directory. Releases are marked **pre-release** while the project is in
`0.x` / alpha; download links and `SHA256SUMS` are on the GitHub Releases page.

## Build

Requirements: Rust toolchain (tested with 1.98; `rust-version = "1.98"`) and a prebuilt
PDFium shared library (~8 MB uncompressed for Linux x64).

```bash
bash scripts/fetch-pdfium.sh     # auto-detects OS/arch -> vendor/pdfium/lib/<platform lib>
cargo build --release            # binary: target/release/pdf2epub-rs
```

`scripts/fetch-pdfium.sh` auto-detects the host OS/architecture and downloads the matching
`bblanchon/pdfium-binaries` asset (default tag `chromium/8230`), installing:

| Host | Asset | Installed library |
|---|---|---|
| Linux x86_64 | `pdfium-linux-x64.tgz` | `vendor/pdfium/lib/libpdfium.so` |
| macOS arm64 | `pdfium-mac-arm64.tgz` | `vendor/pdfium/lib/libpdfium.dylib` |
| macOS x86_64 | `pdfium-mac-x64.tgz` | `vendor/pdfium/lib/libpdfium.dylib` |
| Windows x86_64 (Git Bash/MSYS) | `pdfium-win-x64.tgz` | `vendor/pdfium/lib/pdfium.dll` |

Set `PDFIUM_DEST` to change the install directory; the script works from any current
directory. `PDFIUM_TAG` (default `chromium/8230`) and `PDFIUM_ASSET` (asset filename,
`https://` URL, or local `.tgz` path / `file://` URL for offline use) are available for
custom setups, with integrity checks:

- The four default `chromium/8230` archives are pinned to hard-coded SHA-256 checksums
  verified before extraction; only the expected single library member is extracted from a
  path/link-validated archive and installed atomically.
- `PDFIUM_TAG` overrides and non-pinned assets require `PDFIUM_SHA256` (64 hex characters)
  matching the selected archive; otherwise the script fails closed with an error.

At runtime the platform PDFium library (`libpdfium.so` on Linux, `libpdfium.dylib` on
macOS, `pdfium.dll` on Windows) is searched via `--pdfium-lib PATH`, `PDFIUM_PATH`, the
vendored paths (`vendor/pdfium/lib/<name>`, `vendor/pdfium/<name>`), the current directory
(`<name>`), and beside the executable.

No Python packages are needed for the converter itself. Dependencies: `pdfium-render`,
`zip`, `image`, `regex`, `serde_json` (dev-only: `roxmltree`).

## Releases & versioning

Current version: `0.1.0-alpha.1` (from `Cargo.toml`).

While the project is pre-1.0, version bumps are limited to **patch and pre-release
identifiers only** (no minor/major bumps until the format and CLI are comfortable):
`0.1.0-alpha.1` → `0.1.0-alpha.2` → `0.1.1` → `0.1.1-alpha.1`.

**crates.io publishing is not done yet** — GitHub Releases are the distribution channel.

Release workflow:

1. Bump `version` in `Cargo.toml` and update `Cargo.lock` (for example with
   `cargo check` or `cargo build`).
2. Open a PR to `main`; CI runs `cargo test --locked` and `cargo build --release --locked`
   on Linux with PDFium fetched.
3. After merge, create and push a tag that matches `Cargo.toml` exactly:
   `git tag v<version> && git push origin v<version>` (for example `v0.1.0-alpha.2`).
4. The release workflow validates the tag against `Cargo.toml` (it fails on any
   mismatch), runs the tests, builds the four archives above, generates `SHA256SUMS`, and
   creates the GitHub Release marked **pre-release** (all 0.x releases and hyphenated
   versions are pre-releases for now).

Workflows: `.github/workflows/ci.yml` and `.github/workflows/release.yml`.

## Usage

```bash
pdf2epub-rs INPUT.pdf OUTPUT_DIR [options]
```

Options:

```
--title TEXT            Override book title (default: PDF Info title, else input stem)
--author TEXT           Override author  (default: PDF Info author)
--language CODE         Language code (default: en)
--markdown-only         Skip EPUB generation
--epub-only             Skip Markdown generation
--keep-contents         Keep outline sections titled Contents / Table of Contents
                        (default: skipped to avoid duplicate TOC pages)
--max-pages N           Limit pages processed
--start-page N          1-based page to start from
--pdfium-lib PATH       Path to platform PDFium library (`libpdfium.so`/`libpdfium.dylib`/`pdfium.dll`)
--ai-fallback MODE      never | auto | always   (default: auto; core path is zero-AI)
--ai-command CMD        External command for thin/textless pages (see below)
--ai-backend BACKEND    Optional built-in command template: marker | tesseract
--fallback-dpi N        DPI for rendered pages/figures (default: 150)
--help                  Show help
```

Outputs in `OUTPUT_DIR/`:

- `<slug>.epub` — EPUB 3 package
- `<slug>.md` — combined Markdown (headings, paragraphs, blockquotes, scene breaks,
  images, lists, tables, code fences)
- `images/` — deduplicated images with ASCII-safe names
- `conversion-report.json` — pages, sections, paragraphs, blockquotes, images, tables,
  lists, formulas, scene breaks, skipped sections, warnings, timing

## Optional OCR / AI fallback

The deterministic core never calls AI. For pages with no or thin text layer, `--ai-fallback`
can invoke an external command:

- `never` — never; `auto` (default) — pages with fewer than 40 non-whitespace text chars
  after header/footer removal; `always` — every page.
- A fallback only actually runs when `--ai-command` or `--ai-backend` is supplied.
- The command template is expanded and run with `sh -c` in a temporary directory:

  | Placeholder | Value |
  |---|---|
  | `{pdf}` | temp single-page PDF extracted from the input |
  | `{out}` | path where the command should write Markdown |
  | `{outdir}` | temp output directory (searched recursively for a `.md`) |
  | `{dir}` | temp directory |
  | `{image}` | rendered page PNG at `--fallback-dpi` |
  | `{page}` | 1-based page number |

- Output is taken from `{out}` if non-empty, else the first `.md` under `{outdir}`, else
  stdout. A small Markdown subset is parsed (headings, paragraphs, `**bold**`, `> `
  blockquotes, fenced code, `![alt](relative-image)` images).
- Built-in backend templates:
  - `--ai-backend tesseract` → `tesseract {image} stdout` (needs `tesseract`)
  - `--ai-backend marker` → runs an external marker-pipeline `main.py` on `{pdf}`:
    `"$PDF2EPUB_PYTHON" "$PDF2EPUB_REPO_ROOT/main.py" "{pdf}" "{outdir}" --skip-epub`
    (`PDF2EPUB_PYTHON` defaults to `python3`; `PDF2EPUB_REPO_ROOT` defaults to `.`).
    This needs a Python environment with marker-pdf/PyTorch and its models; it is heavy
    and meant for scanned/complex pages, not the fast path.
- On success the page's content is replaced by the fallback result; failures become
  warnings and fall back to deterministic handling (textless pages are rendered as page
  images).

### AI command samples

Runnable `--ai-command` examples live in [`examples/ai-command/`](examples/ai-command/),
with the full contract, placeholder table, output precedence, Markdown subset, and
`sh -c` quoting/security notes in
[`examples/ai-command/README.md`](examples/ai-command/README.md):

- **Offline Tesseract OCR** — needs `bash` and `tesseract` on `PATH`
  (optional `TESSERACT_LANG`):

  ```bash
  pdf2epub-rs scan.pdf out \
    --ai-command "\"$PWD/examples/ai-command/tesseract-ocr.sh\" {image} {out} {page}"
  ```

- **OpenAI-compatible vision model** — needs `python3` (stdlib only) and a vision API key:

  ```bash
  AI_API_KEY=sk-... AI_MODEL=gpt-4o-mini \
  pdf2epub-rs scan.pdf out --ai-fallback always \
    --ai-command "python3 \"$PWD/examples/ai-command/ai-vision.py\" --image {image} --out {out} --page {page}"
  ```

`--ai-backend marker` remains the built-in marker template on `{pdf}` (and
`--ai-backend tesseract` the built-in simple Tesseract template); the samples above are
optional external scripts, not bundled dependencies.

## Tests

```bash
cargo test                 # debug
cargo test --release       # optimized
```

The test suite is self-contained: every test PDF is synthesized at runtime in Rust by the
test-support writer under `tests/support/` (no Python, no committed binary fixtures, no
network). It covers multi-column reading order, headers/footers, hyphenation, drop caps,
blockquotes/scene breaks, lists/code, headings and outline hierarchy, EPUB structure /
nav / NCX, metadata and CLI errors, images / vector figures / captions, tables, formulas,
textless/AI fallback, encrypted/corrupt/truncated PDFs, and a 200-page scale check.
`libpdfium` is located like the CLI does (`PDFIUM_PATH`, platform library name under
`vendor/pdfium/...`, the current directory, or beside the executable); tests that need it
skip with a message when it is missing. CI (`.github/workflows/ci.yml`) runs
`cargo test --locked` and `cargo build --release --locked` on `ubuntu-latest` after
`scripts/fetch-pdfium.sh`.

## Limitations / caveats

- Text-layer-first: scanned PDFs need the optional OCR/AI fallback or a separate OCR pass.
- Encrypted PDFs are rejected with a clear error (no password CLI option yet).
- The source PDF's own typography limits fidelity (for example, a PDF that embeds only a
  regular font has no italics to preserve).
- Tables: simple ruled grids convert to XHTML/Markdown tables; complex merged-cell tables
  fall back to preserved text/figures. There is no `--tables` mode switch.
- Display formulas are preserved as cropped PNGs with text in `alt`/`figcaption`, not
  converted to LaTeX/MathML.
- RTL scripts are preserved as Unicode text without bidi reordering.
- Complex text layouts (vertical CJK, multi-column academic papers with float figures)
  may need manual review.

## Third-party components

- [PDFium] — BSD-3-Clause (loaded dynamically; fetched by `scripts/fetch-pdfium.sh` and
  bundled in GitHub Release archives). Full upstream license text: `LICENSE-PDFIUM`.
- Prebuilt PDFium binaries from `bblanchon/pdfium-binaries` (tag `chromium/8230`) — MIT
  packaging license: `LICENSE-PDFIUM-BINARIES`.
- `pdfium-render` (MIT OR Apache-2.0), `zip` (MIT), `image` (MIT OR Apache-2.0),
  `regex` (MIT OR Apache-2.0), `serde_json` (MIT OR Apache-2.0), dev `roxmltree` (MIT);
  the full transitive set is pinned in `Cargo.lock`.

See `THIRD_PARTY_NOTICES.md` for the bundled-component notice and `LICENSE-PDFIUM` /
`LICENSE-PDFIUM-BINARIES` for the full PDFium and pdfium-binaries license texts. These
files are also included in every release archive.

[PDFium]: https://pdfium.googlesource.com/pdfium/

## License

MIT — see [LICENSE](LICENSE). Release archives bundle PDFium and its notices; see
`THIRD_PARTY_NOTICES.md`.
