# Third-party notices

`pdf2epub-rs` is licensed under the MIT License; see `LICENSE`.

## PDFium (bundled in release archives)

Prebuilt GitHub Release archives include the PDFium shared library (`libpdfium.so`,
`libpdfium.dylib`, or `pdfium.dll`) beside the executable. PDFium is Copyright 2014 The
PDFium Authors and is distributed under the BSD-3-Clause License. Its full upstream
license text, including the licenses of components bundled into PDFium, is reproduced
verbatim in `LICENSE-PDFIUM`.

The prebuilt binaries come from the `bblanchon/pdfium-binaries` project (release tag
`chromium/8230`). That packaging project is Copyright 2014-2025 Benoit Blanchon and is
distributed under the MIT License; see `LICENSE-PDFIUM-BINARIES`.

Source builds fetch the same library with `scripts/fetch-pdfium.sh`, and source/cargo-install
runs without a local PDFium may download the same pinned `chromium/8230` assets at runtime
(after verifying pinned archive and extracted-library SHA-256 checksums) into a per-user
cache. `pdf2epub-rs` loads PDFium dynamically at runtime; it is not statically linked into
the executable.

## Rust crates

The executable is built from the Rust crates pinned in `Cargo.lock`. Direct dependencies:

- `pdfium-render` — MIT OR Apache-2.0
- `zip` — MIT
- `image` — MIT OR Apache-2.0
- `regex` — MIT OR Apache-2.0
- `serde_json` — MIT OR Apache-2.0
- `ureq` — MIT OR Apache-2.0 (minimal HTTP client; uses the `rustls` TLS backend with
  `ring` instead of OpenSSL)
- `sha2` — MIT OR Apache-2.0
- `flate2` — MIT OR Apache-2.0
- `tar` — MIT OR Apache-2.0
- `libc` (Unix only) — MIT OR Apache-2.0
- `roxmltree` (tests only) — MIT

Transitive dependencies pinned in `Cargo.lock` are distributed under their own permissive
licenses, including MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, 0BSD,
CDLA-Permissive-2.0 (for example `webpki-roots`), and Unlicense. Modern `rustls`/`ring`
crypto crates are Apache-2.0/ISC/MIT licensed. Consult each crate's published license and
`Cargo.lock` for the exact dependency set.
