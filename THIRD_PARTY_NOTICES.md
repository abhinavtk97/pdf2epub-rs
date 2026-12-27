# Third-party notices

`pdf2epub-rs` is licensed under the MIT License; see [LICENSE](LICENSE).

## PDFium (bundled in release archives)

Prebuilt GitHub Release archives include the PDFium shared library (`libpdfium.so`,
`libpdfium.dylib`, or `pdfium.dll`) beside the executable. PDFium is Copyright 2014 The
PDFium Authors and is distributed under the BSD-3-Clause License. Its full upstream
license text, including the licenses of components bundled into PDFium, is reproduced
verbatim in [LICENSE-PDFIUM](LICENSE-PDFIUM).

The prebuilt binaries come from the `bblanchon/pdfium-binaries` project (release tag
`chromium/8230`). That packaging project is Copyright 2014-2025 Benoit Blanchon and is
distributed under the MIT License; see
[LICENSE-PDFIUM-BINARIES](LICENSE-PDFIUM-BINARIES).

Source builds fetch the same library with `scripts/fetch-pdfium.sh` (which verifies the
pinned archive SHA-256), and source/cargo-install runs without a local PDFium may download
the same pinned `chromium/8230` assets at runtime (after verifying pinned archive and
extracted-library SHA-256 checksums) into a per-user cache. `pdf2epub-rs` loads PDFium
dynamically at runtime; it is not statically linked into the executable.

## Rust crates

The executable is built from the Rust crates pinned in `Cargo.lock`. Direct dependencies
(versions pinned in `Cargo.lock` at the time of writing; `Cargo.lock` is authoritative):

- `pdfium-render` 0.9.8 — MIT OR Apache-2.0
- `zip` 9.10.1 — MIT
- `image` 0.25.10 — MIT OR Apache-2.0 (PNG/JPEG features only)
- `regex` 1.13.2 — MIT OR Apache-2.0
- `serde_json` 1.0.157 — MIT OR Apache-2.0
- `ureq` 2.12.1 — MIT OR Apache-2.0 (minimal HTTP client; uses the `rustls` 0.23.49
  TLS backend — Apache-2.0 OR ISC OR MIT — with `ring` 0.17.14 — Apache-2.0 AND ISC —
  instead of OpenSSL)
- `sha2` 0.10.9 — MIT OR Apache-2.0
- `flate2` 1.1.11 — MIT OR Apache-2.0
- `tar` 0.4.47 — MIT OR Apache-2.0
- `libc` 0.2.192 (Unix only) — MIT OR Apache-2.0
- `roxmltree` 0.21.3 (tests only) — MIT OR Apache-2.0

Transitive dependencies pinned in `Cargo.lock` are distributed under their own licenses.
The current lockfile includes permissive terms such as MIT, Apache-2.0, BSD-3-Clause, ISC,
Zlib, 0BSD, Unicode-3.0, CC0-1.0, MIT-0, Unlicense, and CDLA-Permissive-2.0 (for example
`webpki-roots`), with some crates offering alternatives such as
`Apache-2.0 WITH LLVM-exception` or `LGPL-2.1-or-later`. Consult each crate's published
license and `Cargo.lock` for the exact dependency set.
