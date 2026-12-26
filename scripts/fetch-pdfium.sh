#!/usr/bin/env bash
# Fetch and install the prebuilt PDFium shared library for pdf2epub-rs.
#
# Auto-detects the host OS/architecture and downloads the matching asset from
# bblanchon/pdfium-binaries into vendor/pdfium/lib/:
#   Linux x86_64   pdfium-linux-x64.tgz   -> lib/libpdfium.so
#   macOS arm64    pdfium-mac-arm64.tgz   -> lib/libpdfium.dylib
#   macOS x86_64   pdfium-mac-x64.tgz     -> lib/libpdfium.dylib
#   Windows x86_64 pdfium-win-x64.tgz     -> bin/pdfium.dll
#
# Overrides (environment):
#   PDFIUM_TAG   release tag (default: chromium/8230)
#   PDFIUM_ASSET asset filename or full URL (default: detected for host)
#   PDFIUM_DEST  destination directory (default: <repo>/vendor/pdfium;
#                a positional argument also sets it)
# Usage: scripts/fetch-pdfium.sh [DEST]
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST="${1:-${PDFIUM_DEST:-$REPO_ROOT/vendor/pdfium}}"
TAG="${PDFIUM_TAG:-chromium/8230}"
TAG_URL="${TAG//\//%2F}"

os_raw="$(uname -s)"
arch_raw="$(uname -m)"
case "$os_raw" in
  Linux*)
    OS="linux"
    ;;
  Darwin*)
    OS="mac"
    ;;
  MINGW*|MSYS*|CYGWIN*|Windows_NT)
    OS="win"
    ;;
  *)
    echo "fetch-pdfium.sh: unsupported operating system: $os_raw" >&2
    exit 1
    ;;
esac
case "$arch_raw" in
  x86_64|amd64|AMD64)
    ARCH="x64"
    ;;
  arm64|aarch64|ARM64)
    ARCH="arm64"
    ;;
  *)
    echo "fetch-pdfium.sh: unsupported architecture: $arch_raw" >&2
    exit 1
    ;;
esac

case "${OS}-${ARCH}" in
  linux-x64)
    DEFAULT_ASSET="pdfium-linux-x64.tgz"
    MEMBER="lib/libpdfium.so"
    LIB_NAME="libpdfium.so"
    ;;
  mac-arm64)
    DEFAULT_ASSET="pdfium-mac-arm64.tgz"
    MEMBER="lib/libpdfium.dylib"
    LIB_NAME="libpdfium.dylib"
    ;;
  mac-x64)
    DEFAULT_ASSET="pdfium-mac-x64.tgz"
    MEMBER="lib/libpdfium.dylib"
    LIB_NAME="libpdfium.dylib"
    ;;
  win-x64)
    DEFAULT_ASSET="pdfium-win-x64.tgz"
    MEMBER="bin/pdfium.dll"
    LIB_NAME="pdfium.dll"
    ;;
  *)
    echo "fetch-pdfium.sh: unsupported platform ${OS}-${ARCH} (supported: linux-x64, mac-arm64, mac-x64, win-x64)" >&2
    exit 1
    ;;
esac

ASSET="${PDFIUM_ASSET:-$DEFAULT_ASSET}"
case "$ASSET" in
  http://*|https://*)
    URL="$ASSET"
    ASSET_NAME="$(basename "${URL%%\?*}")"
    ;;
  *)
    ASSET_NAME="$(basename "$ASSET")"
    URL="https://github.com/bblanchon/pdfium-binaries/releases/download/${TAG_URL}/${ASSET_NAME}"
    ;;
esac

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $URL" >&2
if ! curl -fsSL --retry 3 --retry-delay 2 --max-time 180 -o "$tmp/$ASSET_NAME" "$URL"; then
  echo "fetch-pdfium.sh: download failed: $URL" >&2
  exit 1
fi

mkdir -p "$tmp/extract"
if ! tar -xzf "$tmp/$ASSET_NAME" -C "$tmp/extract" "$MEMBER"; then
  echo "fetch-pdfium.sh: archive does not contain expected member $MEMBER: $ASSET_NAME" >&2
  exit 1
fi

mkdir -p "$DEST/lib"
cp "$tmp/extract/$MEMBER" "$DEST/lib/$LIB_NAME"
chmod 755 "$DEST/lib/$LIB_NAME"
echo "Installed $DEST/lib/$LIB_NAME" >&2
