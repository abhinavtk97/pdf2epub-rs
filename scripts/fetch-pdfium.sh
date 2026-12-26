#!/usr/bin/env bash
# Fetch and extract prebuilt PDFium shared library for pdf2epub-rs (Rust).
set -euo pipefail
DEST="${1:-$(cd "$(dirname "$0")/.." && pwd)/vendor/pdfium}"
TAG="${PDFIUM_TAG:-chromium%2F8230}"
URL="https://github.com/bblanchon/pdfium-binaries/releases/download/${TAG}/pdfium-linux-x64.tgz"
mkdir -p "$DEST"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
echo "Downloading $URL" >&2
curl -L --fail --max-time 120 -o "$tmp/pdfium-linux-x64.tgz" "$URL"
tar -xzf "$tmp/pdfium-linux-x64.tgz" -C "$DEST" lib/libpdfium.so
echo "Installed $DEST/lib/libpdfium.so" >&2
