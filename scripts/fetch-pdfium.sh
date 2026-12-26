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
# Integrity:
#   The four pinned chromium/8230 archives have hard-coded SHA-256 checksums
#   below. Every archive (downloaded or local) is verified before extraction;
#   only the expected single library member is extracted, archive paths and
#   entry types are validated, and the library is installed atomically.
#
# Overrides (environment):
#   PDFIUM_TAG    release tag (default: chromium/8230). A non-default tag
#                 requires PDFIUM_SHA256.
#   PDFIUM_ASSET  asset filename, https:// URL, or local .tgz path/file://
#                 archive (default: detected for host). Non-pinned assets
#                 require PDFIUM_SHA256.
#   PDFIUM_SHA256 64-hex SHA-256 of the selected archive; required for
#                 PDFIUM_TAG overrides and non-pinned assets.
#   PDFIUM_DEST   destination directory (default: <repo>/vendor/pdfium;
#                 a positional argument also sets it)
# Usage: scripts/fetch-pdfium.sh [DEST]
set -euo pipefail

DEFAULT_TAG="chromium/8230"
DEFAULT_SHA256_LINUX_X64="c6574db9540041abed514ec5ab51a764a281b9c36bee764b81397ac39ead63a8"
DEFAULT_SHA256_MAC_ARM64="ff40366e606f1e8fc60a1bc263794f386ec6ce0c891f714d87f2e7c38e324110"
DEFAULT_SHA256_MAC_X64="2904d29403216a75542c0aa4e3a93854962f46d1ec5cbbc1dac4dd5a4c817a0d"
DEFAULT_SHA256_WIN_X64="87e9e231c61305fb571cd18e2fa19f9d95a2f3604bd2214a82153da9bfaebdfa"
MAX_ARCHIVE_BYTES=16777216
MAX_LIBRARY_BYTES=67108864

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST="${1:-${PDFIUM_DEST:-$REPO_ROOT/vendor/pdfium}}"
TAG="${PDFIUM_TAG:-$DEFAULT_TAG}"
TAG_NORM="$(printf '%s' "$TAG" | sed 's|%2[fF]|/|g')"
TAG_URL="$(printf '%s' "$TAG_NORM" | sed 's|/|%2F|g')"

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

pinned_sha_for_asset() {
  case "$1" in
    pdfium-linux-x64.tgz) printf '%s\n' "$DEFAULT_SHA256_LINUX_X64" ;;
    pdfium-mac-arm64.tgz) printf '%s\n' "$DEFAULT_SHA256_MAC_ARM64" ;;
    pdfium-mac-x64.tgz) printf '%s\n' "$DEFAULT_SHA256_MAC_X64" ;;
    pdfium-win-x64.tgz) printf '%s\n' "$DEFAULT_SHA256_WIN_X64" ;;
    *) return 1 ;;
  esac
}

ASSET_OVERRIDE="${PDFIUM_ASSET:-}"
SOURCE_LOCAL=""
SOURCE_URL=""
if [ -n "$ASSET_OVERRIDE" ]; then
  case "$ASSET_OVERRIDE" in
    file://*)
      SOURCE_LOCAL="${ASSET_OVERRIDE#file://}"
      ASSET_NAME="$(basename "$SOURCE_LOCAL")"
      ;;
    http://*|https://*)
      SOURCE_URL="$ASSET_OVERRIDE"
      ASSET_NAME="$(basename "${SOURCE_URL%%\?*}")"
      ;;
    */*)
      SOURCE_LOCAL="$ASSET_OVERRIDE"
      ASSET_NAME="$(basename "$SOURCE_LOCAL")"
      ;;
    *)
      if [ -f "$ASSET_OVERRIDE" ]; then
        SOURCE_LOCAL="$ASSET_OVERRIDE"
        ASSET_NAME="$(basename "$SOURCE_LOCAL")"
      else
        ASSET_NAME="$ASSET_OVERRIDE"
      fi
      ;;
  esac
else
  ASSET_NAME="$DEFAULT_ASSET"
fi

case "$ASSET_NAME" in
  ""|"."|".."|*/*|*\\*)
    echo "fetch-pdfium.sh: invalid asset filename: $ASSET_NAME" >&2
    exit 1
    ;;
esac

if [ -n "$SOURCE_LOCAL" ]; then
  case "$SOURCE_LOCAL" in
    "~/"*) SOURCE_LOCAL="${HOME}/${SOURCE_LOCAL#??}" ;;
  esac
  if [ ! -f "$SOURCE_LOCAL" ]; then
    echo "fetch-pdfium.sh: local PDFium archive not found or not a regular file: $SOURCE_LOCAL" >&2
    exit 1
  fi
  ARCHIVE_SOURCE="$SOURCE_LOCAL"
else
  if [ -n "$SOURCE_URL" ]; then
    case "$SOURCE_URL" in
      https://*)
        URL="$SOURCE_URL"
        ;;
      *)
        echo "fetch-pdfium.sh: only https:// URLs are allowed for PDFIUM_ASSET: $SOURCE_URL" >&2
        exit 1
        ;;
    esac
  else
    URL="https://github.com/bblanchon/pdfium-binaries/releases/download/${TAG_URL}/${ASSET_NAME}"
  fi
fi

EXPECTED_SHA="${PDFIUM_SHA256:-}"
if [ -n "$EXPECTED_SHA" ]; then
  EXPECTED_SHA="$(printf '%s' "$EXPECTED_SHA" | tr 'A-F' 'a-f')"
  case "$EXPECTED_SHA" in
    ""|*[!0-9a-f]*)
      echo "fetch-pdfium.sh: PDFIUM_SHA256 must be 64 hexadecimal characters" >&2
      exit 1
      ;;
  esac
  if [ "${#EXPECTED_SHA}" -ne 64 ]; then
    echo "fetch-pdfium.sh: PDFIUM_SHA256 must be 64 hexadecimal characters" >&2
    exit 1
  fi
else
  if [ "$TAG_NORM" != "$DEFAULT_TAG" ]; then
    echo "fetch-pdfium.sh: PDFIUM_TAG override '$TAG' requires PDFIUM_SHA256 with the matching archive SHA-256" >&2
    exit 1
  fi
  if ! EXPECTED_SHA="$(pinned_sha_for_asset "$ASSET_NAME")"; then
    echo "fetch-pdfium.sh: no pinned checksum for asset '$ASSET_NAME'; set PDFIUM_SHA256 or use a pinned chromium/8230 asset" >&2
    exit 1
  fi
fi

file_sha256() {
  local file="$1"
  local digest=""
  if command -v sha256sum >/dev/null 2>&1; then
    digest="$(sha256sum "$file" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    digest="$(shasum -a 256 "$file" | awk '{print $1}')"
  elif command -v openssl >/dev/null 2>&1; then
    digest="$(openssl dgst -sha256 "$file" | awk '{print $NF}')"
  else
    echo "fetch-pdfium.sh: no SHA-256 tool found (need sha256sum, shasum, or openssl)" >&2
    return 1
  fi
  printf '%s\n' "$digest" | tr 'A-F' 'a-f'
}

tmp="$(mktemp -d)"
staged_dest=""
cleanup() {
  rm -rf "$tmp"
  if [ -n "$staged_dest" ]; then
    rm -f "$staged_dest"
  fi
}
trap cleanup EXIT

if [ -n "$SOURCE_LOCAL" ]; then
  ARCHIVE="$ARCHIVE_SOURCE"
  echo "Using local archive $ARCHIVE" >&2
else
  ARCHIVE="$tmp/$ASSET_NAME"
  echo "Downloading $URL" >&2
  if ! curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 --retry-delay 2 --max-time 180 --max-filesize "$MAX_ARCHIVE_BYTES" -o "$ARCHIVE" "$URL"; then
    echo "fetch-pdfium.sh: download failed: $URL" >&2
    exit 1
  fi
fi

if [ ! -f "$ARCHIVE" ]; then
  echo "fetch-pdfium.sh: archive not found: $ARCHIVE" >&2
  exit 1
fi
archive_size="$(wc -c < "$ARCHIVE" | tr -d '[:space:]')"
case "$archive_size" in
  ""|*[!0-9]*)
    echo "fetch-pdfium.sh: could not determine archive size: $ARCHIVE" >&2
    exit 1
    ;;
esac
if [ "$archive_size" -le 0 ] || [ "$archive_size" -gt "$MAX_ARCHIVE_BYTES" ]; then
  echo "fetch-pdfium.sh: archive size ($archive_size bytes) is outside the allowed range (1-$MAX_ARCHIVE_BYTES)" >&2
  exit 1
fi

ACTUAL_SHA="$(file_sha256 "$ARCHIVE")"
if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
  echo "fetch-pdfium.sh: SHA-256 mismatch for $ASSET_NAME" >&2
  echo "  expected: $EXPECTED_SHA" >&2
  echo "  actual:   $ACTUAL_SHA" >&2
  exit 1
fi
echo "Verified SHA-256 of $ASSET_NAME" >&2

list="$tmp/archive-list.txt"
if ! tar -tzf "$ARCHIVE" > "$list"; then
  echo "fetch-pdfium.sh: failed to read archive listing: $ASSET_NAME" >&2
  exit 1
fi
if [ ! -s "$list" ]; then
  echo "fetch-pdfium.sh: archive is empty: $ASSET_NAME" >&2
  exit 1
fi
while IFS= read -r entry; do
  case "$entry" in
    ""|/*|*\\*)
      echo "fetch-pdfium.sh: unsafe archive path: $entry" >&2
      exit 1
      ;;
  esac
  rest="$entry"
  while :; do
    comp="${rest%%/*}"
    if [ "$comp" = ".." ]; then
      echo "fetch-pdfium.sh: unsafe archive path component: $entry" >&2
      exit 1
    fi
    if [ "$comp" = "$rest" ]; then
      break
    fi
    rest="${rest#*/}"
  done
done < "$list"

member_count="$(grep -Fxc -- "$MEMBER" "$list" || true)"
if [ "$member_count" -ne 1 ]; then
  echo "fetch-pdfium.sh: archive must contain exactly one '$MEMBER' entry (found $member_count): $ASSET_NAME" >&2
  exit 1
fi

verbose_list="$tmp/archive-verbose.txt"
if ! tar -tvzf "$ARCHIVE" > "$verbose_list"; then
  echo "fetch-pdfium.sh: failed to inspect archive entry types: $ASSET_NAME" >&2
  exit 1
fi
while IFS= read -r entry_line; do
  case "$entry_line" in
    -*|d*)
      ;;
    *)
      echo "fetch-pdfium.sh: archive contains a non-regular entry (links and special files are rejected): $entry_line" >&2
      exit 1
      ;;
  esac
done < "$verbose_list"

mkdir -p "$tmp/extract"
if ! tar -xzf "$ARCHIVE" -C "$tmp/extract" "$MEMBER"; then
  echo "fetch-pdfium.sh: failed to extract expected member $MEMBER from $ASSET_NAME" >&2
  exit 1
fi
extracted="$tmp/extract/$MEMBER"
if [ ! -f "$extracted" ] || [ -L "$extracted" ]; then
  echo "fetch-pdfium.sh: expected a regular file after extraction: $MEMBER" >&2
  exit 1
fi
lib_size="$(wc -c < "$extracted" | tr -d '[:space:]')"
case "$lib_size" in
  ""|*[!0-9]*)
    echo "fetch-pdfium.sh: could not determine extracted library size" >&2
    exit 1
    ;;
esac
if [ "$lib_size" -le 0 ] || [ "$lib_size" -gt "$MAX_LIBRARY_BYTES" ]; then
  echo "fetch-pdfium.sh: extracted library size ($lib_size bytes) is outside the allowed range (1-$MAX_LIBRARY_BYTES)" >&2
  exit 1
fi

mkdir -p "$DEST/lib"
target="$DEST/lib/$LIB_NAME"
staged_dest="$(mktemp "$DEST/lib/.$LIB_NAME.XXXXXX")"
cp "$extracted" "$staged_dest"
chmod 755 "$staged_dest"
mv -f "$staged_dest" "$target"
staged_dest=""
echo "Installed $target" >&2
