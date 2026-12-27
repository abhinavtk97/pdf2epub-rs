# Changelog

All notable changes to this project are documented in this file. The project is still
pre-1.0, so releases follow patch and pre-release increments while `0.x` (see
[Releases & versioning](README.md#releases--versioning)).

## [Unreleased]

Add new entries here before cutting a release.

## [0.1.0] - 2026-12-27

First stable release: a fast, layout-aware, text-layer-first PDF → EPUB 3 / Markdown
converter written in Rust using PDFium (via `pdfium-render`).

### Added

- **Layout and reading order**: multi-column (2/3+ column) detection, paragraph reflow
  and page-crossing continuity, drop caps, epigraph blockquotes, lists, ruled and
  borderless tables, embedded images and vector figures, display formulas, headers and
  footers, ligatures, and line-end hyphenation handling.
- **EPUB 3 output**: valid `mimetype`/container/OPF structure, nested navigation in both
  `nav.xhtml` and `toc.ncx`, per-section XHTML, cover image, CSS, and deterministic
  metadata/IDs, alongside Markdown output.
- **Secure PDFium handling**: verified automatic download of pinned PDFium into a
  per-user cache, plus bring-your-own-library precedence (`--pdfium-lib`, `PDFIUM_PATH`,
  beside-executable, vendored paths).
- **Optional OCR / AI fallback**: `--ai-fallback` with the external `--ai-command` hook,
  including sample scripts under `examples/ai-command/`.
- **Tests and CLI**: a synthetic-PDF test suite (87 tests, no binary fixtures or external
  network) and the `pdf2epub-rs` command-line converter.
- **Release pipeline**: four platform archives (Linux x86_64, macOS arm64/x86_64, Windows
  x86_64) with bundled PDFium and `SHA256SUMS`, GitHub Releases, and crates.io publishing
  via Trusted Publishing (OIDC).

### Changed

- Version promoted from the `0.1.0-alpha.5` pre-release to stable `0.1.0`.
- Release workflow now publishes stable tags (no hyphen) as normal GitHub Releases and
  keeps `--prerelease` only for hyphenated pre-release tags.
- README install, release, and versioning documentation updated for the stable release.

[Unreleased]: https://github.com/abhinavtk97/pdf2epub-rs/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/abhinavtk97/pdf2epub-rs/releases/tag/v0.1.0
