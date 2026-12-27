# pdf2epub-rs

![pdf2epub-rs — Fast, layout-aware PDF to EPUB 3 & Markdown, in Rust](docs/assets/hero.jpg)

[![CI](https://github.com/abhinavtk97/pdf2epub-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/abhinavtk97/pdf2epub-rs/actions/workflows/ci.yml)
[![Release](https://github.com/abhinavtk97/pdf2epub-rs/actions/workflows/release.yml/badge.svg)](https://github.com/abhinavtk97/pdf2epub-rs/actions/workflows/release.yml)
[![crates.io](https://img.shields.io/crates/v/pdf2epub-rs.svg)](https://crates.io/crates/pdf2epub-rs)
[![Downloads](https://img.shields.io/crates/d/pdf2epub-rs.svg)](https://crates.io/crates/pdf2epub-rs)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust 1.98+](https://img.shields.io/badge/rust-1.98%2B-orange.svg)](https://www.rust-lang.org/)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey.svg)](#prebuilt-binaries-github-releases)

Fast, layout-aware, text-layer-first **PDF → EPUB 3 / Markdown** converter written in Rust.

It is designed for born-digital PDFs (books, papers, reports) that have a real embedded
text layer and PDF bookmarks/outline. It reads the PDF with [PDFium] (via `pdfium-render`),
rebuilds reading order, paragraphs and semantic blocks from geometry, and writes a valid
EPUB 3 + clean Markdown in seconds with low memory — no Python, no PyTorch, no AI model
downloads on the normal path.

Scanned or mostly-image pages can optionally be handed to an external OCR/AI command (for
example Tesseract, marker-pdf, or your own script) through the `--ai-fallback` hook.

[Features](#features) · [Install](#install) · [Prebuilt binaries](#prebuilt-binaries-github-releases) · [Build](#build) · [PDFium download & cache](#automatic-pdfium-download--cache) · [Usage](#usage) · [OCR / AI fallback](#optional-ocr--ai-fallback) · [Tests](#tests) · [Checks](#checks) · [Releases & versioning](#releases--versioning) · [Limitations](#limitations--caveats) · [Third-party components](#third-party-components) · [License](#license)

## Features

- **Outline-driven structure**: nested PDF outline → `nav.xhtml` + `toc.ncx` + section
  headings; pages before the first outline entry become a synthetic `Cover` section
  (when conversion starts at page 1); shared-page or empty outline entries are handled
  without duplicating content; printed `Contents` / `Table of Contents` outline sections
  are skipped by default (`--keep-contents` keeps them).
- **Layout / reading order**: multi-column pages (2/3+ columns by whitespace gutters,
  full-width headings spanning columns), sidebars, indentation/leading-based paragraph
  reflow, page-crossing paragraph continuity, rotated pages and CropBox geometry.
- **Typography**: drop-cap merge (`T` + `he garden…` → `The garden…`, including quoted
  drop caps), smaller-font epigraph blockquotes at the top of a section with preserved
  line breaks, scene breaks (`* * *`, `***`, `· · ·`, and dash/bullet variants), bold
  spans, bullet/numbered/nested lists, monospace code blocks, font-size heading
  heuristics, and marker-introduced small bottom footnotes (`<aside class="footnote">`
  in XHTML, `[^note]:` lines in Markdown).
- **Text cleanup**: NBSP normalization, ligatures (`ﬁ ﬂ ﬀ ﬃ ﬄ`, plus `ﬅ ﬆ`) normalized
  to ASCII while preserving curly quotes/dashes/ellipsis, line-end hyphen joining (hard
  and soft hyphens, including reflowed `word- continued` splits), XML-safe escaping,
  UTF-8 / non-Latin script preservation.
- **Headers/footers**: repeated text and page numbers in top/bottom bands are detected per
  section and dropped while near-margin body text is kept.
- **Images and figures**: embedded raster images are re-encoded to PNG, extracted once
  and deduped by content hash; the first embedded image on page 1 (or a rendered page-1
  fallback) is marked as the EPUB `cover-image`; vector-only figures/diagrams are rendered
  to PNG at `--fallback-dpi` and placed in reading order; figure/table captions are
  associated where detectable (`<figcaption>` / `<caption>`). Images supplied by an
  external AI-command Markdown result keep their extension and are deduped the same way.
- **Tables**: geometric detection of ruled tables (and borderless tables with strong
  tabular signals; table-like prose is rejected) → XHTML
  `<table><thead>/<tbody><tr><th>/<td>` with optional `<caption>`, and Markdown pipe
  tables; table cell text is not duplicated as paragraphs.
- **Formulas/math**: display-formula regions (detected from math fonts/symbols) are
  preserved as cropped PNG figures with their text in `alt`/`figcaption`; inline math
  symbols survive as UTF-8 text.
- **EPUB 3 output**: `mimetype` first and stored, `META-INF/container.xml`,
  `OPS/package.opf`, nested `OPS/nav.xhtml`, `OPS/toc.ncx`, per-section XHTML, extracted /
  rendered images, `OPS/styles.css`; cover image with `cover-image` property;
  deterministic identifier and `dcterms:modified` derived from PDF metadata.
- **Deterministic**: same input → same logical output (stable IDs/metadata); no network
  calls in the core conversion path (the only network access is the optional PDFium
  auto-download).

## Install

`cargo install pdf2epub-rs` picks up the latest stable release (`0.1.0`); pre-release
versions must be requested explicitly with `--version <pre-release>`. The project is
still pre-1.0, so minor/major behavior and CLI details may evolve:

```bash
cargo install pdf2epub-rs
cargo install pdf2epub-rs --version 0.1.0          # pin the stable release
cargo install pdf2epub-rs --version 0.1.1-alpha.1  # install a pre-release
```

To build the latest `main` directly from source instead:

```bash
cargo install --git https://github.com/abhinavtk97/pdf2epub-rs --locked
```

Both `cargo install` forms build the binary from source and do not bundle PDFium: on first
conversion the binary verifies and downloads the pinned PDFium library into the per-user
cache (or uses your own with `--pdfium-lib` / `PDFIUM_PATH`). For an offline or
self-contained install, use a GitHub Release archive instead — PDFium is bundled beside
the executable and nothing is downloaded.

## Prebuilt binaries (GitHub Releases)

Every GitHub Release attaches self-contained archives for the supported targets; PDFium
is bundled inside each archive, so there is nothing else to download:

| Target triple | Build runner | Archive |
|---|---|---|
| `x86_64-unknown-linux-gnu` | `ubuntu-22.04` | `.tar.gz` |
| `aarch64-apple-darwin` | `macos-15-intel` (cross-compiled) | `.tar.gz` |
| `x86_64-apple-darwin` | `macos-15-intel` | `.tar.gz` |
| `x86_64-pc-windows-msvc` | `windows-latest` | `.zip` |

Archives are named `pdf2epub-rs-v<version>-<target>.tar.gz` (`.zip` on Windows) and contain
one top-level folder with the executable, the matching PDFium library beside it, `README.md`,
`LICENSE`, `LICENSE-PDFIUM`, `LICENSE-PDFIUM-BINARIES`, `THIRD_PARTY_NOTICES.md`, and the
`examples/ai-command/` samples. The release also attaches `SHA256SUMS` covering every archive.

```bash
sha256sum -c SHA256SUMS   # Linux; on macOS use: shasum -a 256 -c SHA256SUMS
tar -xzf pdf2epub-rs-v0.1.0-x86_64-unknown-linux-gnu.tar.gz
cd pdf2epub-rs-v0.1.0-x86_64-unknown-linux-gnu
./pdf2epub-rs input.pdf output
```

On Windows unzip the archive and run `pdf2epub-rs.exe` from the extracted folder. No
`--pdfium-lib` flag or `scripts/fetch-pdfium.sh` run is needed: the binary finds the PDFium
library in its own directory. Release archives **never auto-download** PDFium; absent an
explicit `--pdfium-lib` / `PDFIUM_PATH`, the bundled library beside the executable always
takes precedence over the cache and the network. Stable tags (no hyphen, for example
`v0.1.0`) publish normal GitHub Releases, while tags with a pre-release suffix (for example
`v0.1.1-alpha.1`) are marked **pre-release**; download links and `SHA256SUMS` are on the
GitHub Releases page.

## Build

Build requirements: Rust toolchain 1.98+ (`rust-version = "1.98"`). Running the binary or
the test suite also needs a prebuilt PDFium shared library (~8 MB uncompressed for Linux
x64); fetch it ahead of time or let the binary auto-download it on first conversion.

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

Set `PDFIUM_DEST` (or pass `DEST` as the first argument) to change the install directory;
the script works from any current directory. `PDFIUM_TAG` (default `chromium/8230`) and
`PDFIUM_ASSET` (asset filename, `https://` URL, or local `.tgz` path / `file://` URL for
offline use) are available for custom setups, with integrity checks:

- The four default `chromium/8230` archives are pinned to hard-coded SHA-256 checksums
  verified before extraction; only the expected single library member is extracted from a
  path/link-validated archive and installed atomically. Archive size is capped at 16 MiB
  and the extracted library at 64 MiB.
- `PDFIUM_TAG` overrides and non-pinned assets require `PDFIUM_SHA256` (64 hex characters)
  matching the selected archive; otherwise the script fails closed with an error.

At runtime the platform PDFium library (`libpdfium.so` on Linux, `libpdfium.dylib` on
macOS, `pdfium.dll` on Windows) is searched in the precedence order documented under
[Automatic PDFium download & cache](#automatic-pdfium-download--cache): explicit
`--pdfium-lib PATH`, `PDFIUM_PATH`, beside the executable, vendored paths
(`vendor/pdfium/lib/<name>`, `vendor/pdfium/<name>`, legacy `rust/vendor/pdfium/lib/<name>`,
and the current directory `<name>`), the verified per-user cache, and finally the pinned
automatic download (unless disabled).

No Python packages are needed for the converter itself. Direct dependencies: `pdfium-render`,
`zip` (9.10.1, deflate only), `image` (PNG/JPEG only), `regex`, `serde_json`, `ureq` (rustls
with `ring`, no OpenSSL), `sha2`, `flate2`, `tar`, and `libc` (Unix); dev-only: `roxmltree`.

## Automatic PDFium download & cache

Source builds (`cargo install` from crates.io or git, `cargo build --release`) and manual
clones may not have a local PDFium library. When no local library is found and downloads
are not disabled, `pdf2epub-rs` downloads the exact pinned PDFium release for the detected
OS/architecture into a per-user cache, verifies it, and loads it from there. The first
conversion needs network access; later runs use the verified cache with zero network
requests. Release archives already bundle the library beside the executable and never use
the network. Automatic download supports Linux x86_64, macOS arm64/x86_64, and Windows
x86_64; other platforms get a clear error and need a local library.

### Library precedence

1. **`--pdfium-lib PATH`** — explicit library. If the path is missing/not a file, the run
   fails with a clear error; it **never** falls back or auto-downloads. If the file exists
   but is not a compatible PDFium library, binding fails cleanly with no download.
2. **`PDFIUM_PATH`** environment variable — same explicit semantics: a missing/invalid path
   is an error and never triggers a download or fallback.
3. **Library beside the executable** — `libpdfium.so` / `libpdfium.dylib` / `pdfium.dll`
   in the executable's directory (this is how release archives work). Always wins over the
   cache and never touches the network.
4. **Vendored / local source-tree paths** — for each platform library name, checked in
   order:
   - `vendor/pdfium/lib/<name>`, `vendor/pdfium/<name>`, and legacy
     `rust/vendor/pdfium/lib/<name>` relative to the current working directory;
   - the same three paths relative to the package manifest directory (the compile-time
     `CARGO_MANIFEST_DIR`);
   - `vendor/pdfium/lib/<name>`, `../vendor/pdfium/lib/<name>`, and
     `../../vendor/pdfium/lib/<name>` relative to the executable directory;
   - `<name>` in the current working directory.
5. **Verified per-user cache** — existing cached library re-verified on every run (pinned
   size where available + SHA-256); a valid hit makes zero network requests.
   Corruption/hash mismatch is treated as missing (never loaded).
6. **Pinned automatic download** — Linux x86_64, macOS aarch64, macOS x86_64, and Windows
   x86_64, unless disabled by `--no-download` or `PDF2EPUB_NO_DOWNLOAD`.
7. **Actionable error** — tells you to supply `--pdfium-lib PATH` / `PDFIUM_PATH` and how
   to enable/disable automatic download, including the cache path checked and the local
   paths tried.

### Bring your own PDFium (any compatible version)

User-supplied PDFium always wins, and automatic download only runs when nothing local
exists. To use your own PDFium build (any compatible PDFium version, not just the pinned
one):

- Pass `--pdfium-lib PATH` or set `PDFIUM_PATH=/path/to/library`, or
- Replace/place the library (`libpdfium.so`, `libpdfium.dylib`, or `pdfium.dll`) beside the
  executable, or
- Place it at one of the vendored paths above (`vendor/pdfium/lib/<name>`).

Local user-supplied/vendored/bundled libraries are not hash-checked against the pinned
cache checksums, and the auto-downloader never overrides or replaces them. The cache is
only consulted when none of those local locations exist.

### Cache locations

`PDF2EPUB_CACHE_DIR` overrides the cache root (handy for tests and power users). Otherwise:

| Platform | Cache root |
|---|---|
| Linux | `$XDG_CACHE_HOME/pdf2epub-rs` if `XDG_CACHE_HOME` is absolute, else `$HOME/.cache/pdf2epub-rs` |
| macOS | `$HOME/Library/Caches/pdf2epub-rs` |
| Windows | `%LOCALAPPDATA%\pdf2epub-rs` (falls back to `%USERPROFILE%\AppData\Local\pdf2epub-rs`) |

If no cache root can be determined (for example `HOME` is unset on Unix), the run errors
and asks for `PDF2EPUB_CACHE_DIR`.

Layout: `<cache root>/pdfium/chromium-8230/<lib name>` (for example
`~/.cache/pdf2epub-rs/pdfium/chromium-8230/libpdfium.so`). Custom mirror/test pins use
`<cache root>/pdfium/custom-<first 16 hex of archive SHA-256>/<lib name>` and are verified
against the supplied hashes on every run.

### Pinned PDFium (tag `chromium/8230`)

| Target | Asset | Archive SHA-256 | Archive bytes | Extracted member | Library SHA-256 | Library bytes |
|---|---|---|---|---|---|---|
| Linux x86_64 | `pdfium-linux-x64.tgz` | `c6574db9540041abed514ec5ab51a764a281b9c36bee764b81397ac39ead63a8` | 4,045,160 | `lib/libpdfium.so` | `340067b494c56e33cd99e952cb0f35e34b66e2bc5a92681b877ea3a54162c931` | 8,284,520 |
| macOS arm64 | `pdfium-mac-arm64.tgz` | `ff40366e606f1e8fc60a1bc263794f386ec6ce0c891f714d87f2e7c38e324110` | 3,755,723 | `lib/libpdfium.dylib` | `ac0ad7e1b5719394147d718318a7d0023adb9b316e51dddffb8c77db09f0be2e` | 7,623,872 |
| macOS x86_64 | `pdfium-mac-x64.tgz` | `2904d29403216a75542c0aa4e3a93854962f46d1ec5cbbc1dac4dd5a4c817a0d` | 3,989,842 | `lib/libpdfium.dylib` | `9925aec6bab773c71322c02bc9ae68969d536a4c8ceaa75129bad61dc9ccabe2` | 8,080,744 |
| Windows x86_64 | `pdfium-win-x64.tgz` | `87e9e231c61305fb571cd18e2fa19f9d95a2f3604bd2214a82153da9bfaebdfa` | 4,169,186 | `bin/pdfium.dll` | `1e87882fd4e480fc1ced12d6fb5c1b39f0d920f00a228832422cc8bbc128cb8f` | 7,876,608 |

Fixed HTTPS URLs:
`https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/<asset>`.
The same hashes and sizes are compiled into the binary and hard-coded in
`scripts/fetch-pdfium.sh`.

### Verification, extraction, and cache safety

- The download is in-process (no `curl`/`tar` shelling out) with 15 s connect / 30 s
  read / 30 s write timeouts, at most 4 redirects, fixed HTTPS URLs, and a 12 MiB
  compressed archive cap (declared `Content-Length` and streamed bytes are both bounded).
- The pinned archive size and SHA-256 are verified **before** any decompression or parsing.
  On mismatch the run fails closed and nothing is written to the cache.
- Archives are parsed in memory with a 64 MiB decompressed-stream cap. Only the exact
  expected regular-file member is read (max 32 MiB); absolute paths, `..`, backslashes,
  symlinks, hardlinks, devices, FIFOs, duplicate expected members, oversized entries, and
  unexpected members (for custom-pinned archives) are rejected. No other member is ever
  extracted or written to disk. The hash-verified pinned release archives contain safe
  docs/headers beside the library; those entries are validated and skipped, never
  extracted. Custom-pinned archives must contain only the expected single regular-file
  member.
- The extracted library SHA-256 (and pinned size) is verified **before** the cache is
  touched.
- Cache directories are created owner-only (`0700` on Unix) without changing permissions
  of pre-existing user directories. Cache reads check `symlink_metadata` and use
  `O_NOFOLLOW` on Unix; symlinked/non-regular cache files are treated as invalid, never
  loaded. Installs write a uniquely named `create_new` temp file (owner-only `0700` on
  Unix) in the same directory, `fsync`/close, set owner-only permissions, then atomically
  rename into place; temp files are cleaned on failure.
- Every cache hit re-verifies size (for pinned builds) and SHA-256. A tampered cache file
  is rejected and, when downloads are enabled, replaced atomically; with downloads
  disabled the run errors clearly and never loads it.

### Disabling automatic download

- CLI flag `--no-download` (also shown in `--help`), or
- environment variable `PDF2EPUB_NO_DOWNLOAD=1` (truthy values: `1`, `true`, `yes`,
  case-insensitive and trimmed; any other value leaves download enabled).

With opt-out, no network request is attempted; a valid verified cache or local library is
still used, otherwise the run fails with the actionable missing-library error. The
`--pdfium-lib` and `PDFIUM_PATH` explicit paths never download regardless of these
settings.

### Custom mirror / testing override (advanced)

For mirrors or loopback tests, all three environment variables must be supplied together:

```bash
PDF2EPUB_PDFIUM_URL=https://mirror.example/pdfium-linux-x64.tgz PDF2EPUB_PDFIUM_SHA256=<64-hex archive SHA-256> PDF2EPUB_PDFIUM_LIB_SHA256=<64-hex extracted-library SHA-256> pdf2epub-rs input.pdf output
```

- Missing any of the three (or setting the URL without both hashes) is an error.
- The URL must be `https://` or loopback `http://127.0.0.1` / `http://localhost`
  (loopback HTTP exists only for local tests); other plain HTTP/URL schemes are rejected,
  including redirects to them.
- Custom-pinned archives must contain exactly the expected single regular-file member and
  are verified against both supplied hashes; the cache uses the separate
  `custom-<archive-sha-prefix>` directory. The override applies only to that process and
  the pins are never persisted as trusted defaults.
- **Security note:** the supplied hashes become the trust anchor for that run, equivalent
  to explicitly choosing a local library file. Only use hashes you obtained independently
  from a trusted source.

### Network behavior summary

- Bundled release archive (library beside executable), explicit `--pdfium-lib` /
  `PDFIUM_PATH`, vendored library, or valid cache hit: **zero network requests**.
- Network is only attempted when no local/vendored library exists, the cache is missing or
  invalid, and automatic download is not disabled.
- Release archives **never auto-download**.

## Usage

```bash
pdf2epub-rs INPUT.pdf OUTPUT_DIR [options]
```

Options:

```
--title TEXT              Override book title (default: PDF metadata title, else input stem)
--author TEXT             Override author (default: PDF metadata author)
--language CODE           Language code (default: en)
--markdown-only           Skip EPUB generation
--epub-only               Skip Markdown generation
--keep-contents           Keep outline Contents / Table of Contents sections
                          (default: skipped to avoid duplicate TOC pages)
--max-pages N             Maximum number of pages to process
--start-page N            1-based page number to start from
--pdfium-lib PATH         Path to platform PDFium library (libpdfium.so/libpdfium.dylib/pdfium.dll)
--no-download             Disable automatic PDFium download fallback (also PDF2EPUB_NO_DOWNLOAD=1)
--ai-fallback MODE        never | auto | always   (default: auto; core path is zero-AI)
--ai-command CMD          External command for thin/textless pages (see below)
--ai-backend BACKEND      Optional built-in command template: marker | tesseract
--fallback-dpi N          DPI for rendered fallback/vector figures and AI page images (default: 150)
--help, -h                Show help
```

Options that take a value accept both `--flag VALUE` and `--flag=VALUE`. `--markdown-only`
and `--epub-only` cannot be combined. `--start-page` and `--max-pages` select a 1-based
page window (the page count in the report reflects only pages processed).

Outputs in `OUTPUT_DIR/`:

- `<slug>.epub` — EPUB 3 package
- `<slug>.md` — combined Markdown (headings, paragraphs, blockquotes, scene breaks,
  images, lists, tables, code fences, footnote definitions, formula images)
- `images/` — deduplicated images with ASCII-safe names (existing files directly inside
  `images/` are removed before writing)
- `conversion-report.json` — input/output paths, title/author/language, pages processed
  vs. total PDF pages, sections, outline entries, headings, paragraphs, blockquotes, scene
  breaks, tables, lists, code blocks, formulas, images/image files/placements, cover
  image, skipped sections, text chars, output filenames, PDFium library used, AI fallback
  settings, warnings, and timing

`<slug>` is derived from the input filename stem (ASCII-lowercased, non-alphanumeric runs
collapsed to `-`; `document` if empty).

## Optional OCR / AI fallback

The deterministic core never calls AI. For pages with no or thin text layer, `--ai-fallback`
can invoke an external command (for example Tesseract, marker-pdf, or your own script).
Tesseract and marker are external tools, not bundled dependencies.

- `never` — never; `auto` (default) — pages with fewer than 40 non-whitespace text chars
  after header/footer removal; `always` — every page.
- A fallback only actually runs when `--ai-command` or `--ai-backend` is supplied. With
  neither configured (the default), `--ai-fallback auto` calls nothing and textless pages
  are deterministically rendered as page images.
- If both are supplied, a non-empty `--ai-command` takes precedence over `--ai-backend`.
- The command template is expanded and run with `sh -c` in a fresh per-page temporary
  directory under the system temp directory (`pdf2epub-rs-ai-<pid>-<page>`), which is
  removed after the page is processed:

  | Placeholder | Value |
  |---|---|
  | `{pdf}` | temp single-page PDF extracted from the input |
  | `{out}` | path where the command should write Markdown |
  | `{outdir}` | temp output directory (searched recursively for a `.md`) |
  | `{dir}` | temp working directory used for the command |
  | `{image}` | rendered page PNG at `--fallback-dpi` |
  | `{page}` | 1-based page number |

- Output is taken from `{out}` if non-empty, else the first `.md` under `{outdir}`, else
  stdout. A non-zero exit status with usable output still uses that output; absent/empty
  output records a warning (exit code and a stderr excerpt where available) and falls back
  to deterministic handling. A small Markdown subset is parsed: `#`–`######` headings,
  paragraphs with `**bold**`, `> ` blockquotes, fenced code blocks, and
  `![alt](relative-image)` images. Images are resolved relative to the Markdown file's
  directory (or the temp directory for `{out}`/stdout output), copied into the output
  `images/` directory as `p<page>-ai-img[-N].<ext>` (deduped by content hash); a missing
  image file adds a warning.
  Lists and Markdown tables are emitted as paragraph text on this path.
- **Windows note**: commands run via `sh -c`, so AI fallback on Windows needs a POSIX `sh`
  (for example Git Bash/MSYS2) on `PATH`; external scripts must also be runnable from it.
  If `sh` or the command cannot start, the failure becomes a warning and deterministic
  fallback is used.
- Built-in backend templates:
  - `--ai-backend tesseract` → `tesseract {image} stdout` (needs `tesseract` and `sh` on
    `PATH`).
  - `--ai-backend marker` → runs an external marker-pipeline checkout's `main.py` on
    `{pdf}`: `"<PDF2EPUB_PYTHON>" "<PDF2EPUB_REPO_ROOT>/main.py" "{pdf}" "{outdir}" --skip-epub`.
    `PDF2EPUB_PYTHON` defaults to `python3`; `PDF2EPUB_REPO_ROOT` defaults to `.`. Because
    the command runs in the per-page temp directory, set `PDF2EPUB_REPO_ROOT` to the
    absolute path of your marker checkout. This needs a Python environment with
    marker-pdf/PyTorch and its models; it is heavy and meant for scanned/complex pages, not
    the fast path.
- On success the page's content is replaced by the fallback result; failures become
  warnings and fall back to deterministic handling (textless pages are rendered as page
  images).

### AI command samples

Runnable `--ai-command` examples live in [`examples/ai-command/`](examples/ai-command/),
with the full contract, placeholder table, output precedence, Markdown subset, image
handling, built-in backend notes, and `sh -c` quoting/security notes in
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
cargo test --locked        # CI mode, uses the committed Cargo.lock
```

The suite has 87 tests at the time of writing (29 unit tests in `src/` and 58 integration
tests under `tests/`). Every test PDF is synthesized at runtime in Rust by the test-support
writer under `tests/support/` (no committed binary fixtures and no external network; the
only HTTP traffic is loopback test servers). It covers multi-column reading order,
headers/footers, hyphenation, drop caps, blockquotes/scene breaks, lists/code, headings and
outline hierarchy, EPUB structure / nav / NCX, metadata and CLI errors, images / vector
figures / captions, tables, formulas, textless/AI fallback, encrypted/corrupt/truncated
PDFs, a 200-page scale check, and the AI-command sample scripts. The sample-script tests
invoke local `bash`/`python3` (the vision sample test skips if `python3` is not on `PATH`).

Integration tests that need PDFium look for it via `PDFIUM_PATH`, then
`vendor/pdfium/lib/<name>`, `vendor/pdfium/<name>`, or `../vendor/pdfium/lib/<name>`
relative to the package manifest, then the platform library beside the test executable.
Tests that need it skip with a `SKIP ...: PDFium library not found; set PDFIUM_PATH or run
scripts/fetch-pdfium.sh` message when it is missing. The test harness does not use the
runtime cache or auto-downloader; run `scripts/fetch-pdfium.sh` or set `PDFIUM_PATH` to
exercise those tests. The auto-download/cache module additionally runs deterministic unit
and loopback-HTTP tests with synthetic archives (checksum failures, malicious tar entries,
oversized/truncated responses, cache tampering/symlinks, opt-out and precedence) without
any real network.

## Checks

- **CI** ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)): on pushes and pull
  requests to `main`, installs Rust stable, fetches PDFium via `scripts/fetch-pdfium.sh`,
  runs `cargo test --locked`, and runs `cargo build --release --locked` on `ubuntu-latest`.
- **Tests**: 87 tests (29 unit + 58 integration) covering synthetic PDFs, reading
  order/layout, typography, images/tables/formulas, EPUB structure, CLI/error handling,
  PDFium download/cache safety, and the AI fallback samples; see [Tests](#tests).
- **Release** ([`.github/workflows/release.yml`](.github/workflows/release.yml)): validates
  that the pushed tag matches `Cargo.toml`, runs `cargo test --locked`, builds the four
  platform archives with pinned/verified PDFium, writes `SHA256SUMS`, publishes a GitHub
  Release (pre-release only for hyphenated pre-release tags), and publishes to crates.io
  via Trusted Publishing (OIDC, no stored token; skips if the version is already on
  crates.io).
- CI does not currently run `cargo fmt --check` or `cargo clippy` gates.

## Releases & versioning

Current version: `0.1.0` (from `Cargo.toml`). See [CHANGELOG.md](CHANGELOG.md) for release
history.

While the project is pre-1.0, version bumps are limited to **patch and pre-release
identifiers only** (no minor/major bumps until the format and CLI are comfortable):
`0.1.0` → `0.1.1` → `0.1.1-alpha.1`.

Distribution is via GitHub Releases (platform archives + `SHA256SUMS`) and crates.io
(source crate published by Trusted Publishing). Stable tags without a hyphen (for example
`v0.1.0`) publish normal GitHub Releases; tags with a pre-release suffix containing `-`
(for example `v0.1.1-alpha.1`) publish **pre-releases**.

Release process:

1. Bump `version` in `Cargo.toml`, update `Cargo.lock` (for example with `cargo check` or
   `cargo build`), and update [CHANGELOG.md](CHANGELOG.md).
2. Open a PR to `main`; CI runs `cargo test --locked` and `cargo build --release --locked`
   on `ubuntu-latest` with PDFium fetched.
3. After merge, create and push a tag that matches `Cargo.toml` exactly:
   `git tag v<version> && git push origin v<version>` (for example `v0.1.0`).
4. `.github/workflows/release.yml` runs four jobs:
   - **validate** — verifies the tag equals `v<Cargo.toml version>` (fails on any
     mismatch), fetches PDFium, and runs `cargo test --locked`.
   - **build** — matrix: `x86_64-unknown-linux-gnu` on `ubuntu-22.04`;
     `aarch64-apple-darwin` and `x86_64-apple-darwin` both on `macos-15-intel` (arm64
     cross-compiled with `rustup target add`); `x86_64-pc-windows-msvc` on
     `windows-latest`. Each job fetches the pinned PDFium asset for its target, runs
     `cargo build --release --locked --target <target>`, packages the archive with
     `scripts/package-release.sh`, and uploads it.
   - **publish** — downloads the four archives, requires exactly four, creates
     `SHA256SUMS`, refuses to overwrite an existing GitHub Release, and creates the GitHub
     Release with `--generate-notes`. Tags containing `-` (for example `v0.1.1-alpha.1`)
     also get `--prerelease`; stable tags (for example `v0.1.0`) create a normal release.
   - **publish-crate** — checks the crates.io sparse index and skips if this exact version
     is already published; otherwise authenticates with crates.io Trusted Publishing via
     `rust-lang/crates-io-auth-action@v1` (OIDC `id-token: write`, no stored token) and
     runs `cargo publish --locked`.

crates.io Trusted Publisher configuration for this repository (set on crates.io):

- Repository: `abhinavtk97/pdf2epub-rs`
- Workflow: `release.yml`
- Environment: none (leave blank)

The `publish-crate` job requests `id-token: write` and does not use a stored
`CARGO_REGISTRY_TOKEN` secret.

## Limitations / caveats

- Text-layer-first: scanned or image-only pages need the optional OCR/AI fallback or a
  separate OCR pass; without it, textless pages are embedded as page images.
- Encrypted PDFs are rejected with a clear error (no password CLI option yet).
- The source PDF's own typography limits fidelity: inline emphasis is detected as bold
  (`<strong>` / `**bold**`); italics, underline, superscript/subscript and other styles
  are not preserved, and a PDF that embeds only a regular font has no italics to preserve
  anyway.
- Tables: simple ruled grids convert to XHTML/Markdown tables; borderless tables need
  strong tabular signals (bold/uppercase header or short cells) and complex merged-cell
  tables fall back to preserved text/figures. There is no `--tables` mode switch.
- Display formulas are preserved as cropped PNGs with text in `alt`/`figcaption`, not
  converted to LaTeX/MathML.
- RTL scripts are preserved as Unicode text without bidi reordering.
- Rotated pages and CropBox use PDFium's page geometry; unusual transforms may still need
  review.
- Complex text layouts (vertical CJK, multi-column academic papers with float figures)
  may need manual review.
- On Windows, `scripts/fetch-pdfium.sh` needs Git Bash/MSYS2 (or use a release archive /
  prebuilt `pdfium.dll` beside the executable), and AI fallback needs a POSIX `sh` on
  `PATH` (for example Git Bash/MSYS2).

## Third-party components

- [PDFium] — BSD-3-Clause (loaded dynamically; fetched by `scripts/fetch-pdfium.sh`, by
  the runtime auto-downloader, and bundled in GitHub Release archives). Full upstream
  license text: [LICENSE-PDFIUM](LICENSE-PDFIUM).
- Prebuilt PDFium binaries from `bblanchon/pdfium-binaries` (tag `chromium/8230`) — MIT
  packaging license: [LICENSE-PDFIUM-BINARIES](LICENSE-PDFIUM-BINARIES).
- `pdfium-render` (MIT OR Apache-2.0), `zip` (MIT), `image` (MIT OR Apache-2.0),
  `regex` (MIT OR Apache-2.0), `serde_json` (MIT OR Apache-2.0), `ureq` (MIT OR
  Apache-2.0, rustls/ring backend), `sha2` (MIT OR Apache-2.0), `flate2` (MIT OR
  Apache-2.0), `tar` (MIT OR Apache-2.0), `libc` (MIT OR Apache-2.0), dev `roxmltree`
  (MIT OR Apache-2.0); the full transitive set is pinned in `Cargo.lock`.

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the bundled-component notice and
[LICENSE-PDFIUM](LICENSE-PDFIUM) / [LICENSE-PDFIUM-BINARIES](LICENSE-PDFIUM-BINARIES) for
the full PDFium and pdfium-binaries license texts. These files are also included in every
release archive.

[PDFium]: https://pdfium.googlesource.com/pdfium/

## License

MIT — see [LICENSE](LICENSE). Release archives bundle PDFium and its notices; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
