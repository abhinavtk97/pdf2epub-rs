#!/usr/bin/env bash
# Build and package a pdf2epub-rs release archive for one Rust target.
#
# Usage: scripts/package-release.sh [TAG] [TARGET]
#
# Environment:
#   RELEASE_TAG (or GITHUB_REF_NAME)  release tag, e.g. v0.1.0-alpha.4
#   TARGET       Rust target triple (default: host target from rustc)
#   DIST_DIR     output directory (default: <repo>/dist)
#   SKIP_BUILD=1 skip cargo build (the release binary must already exist)
#   PDFIUM_ASSET forwarded to scripts/fetch-pdfium.sh if PDFium is not vendored
#
# Produces:
#   dist/pdf2epub-rs-<tag>-<target>.tar.gz  (or .zip for Windows targets)
#   dist/SHA256SUMS
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

DIST_DIR="${DIST_DIR:-$REPO_ROOT/dist}"

cargo_version() {
  awk '
    /^\[package\]/ { in_pkg = 1; next }
    /^\[/ { in_pkg = 0 }
    in_pkg && /^version[[:space:]]*=/ {
      line = $0
      sub(/^version[[:space:]]*=[[:space:]]*"/, "", line)
      sub(/".*$/, "", line)
      print line
      exit
    }
  ' Cargo.toml
}

TAG="${RELEASE_TAG:-${GITHUB_REF_NAME:-${1:-}}}"
if [ -z "$TAG" ]; then
  TAG="v$(cargo_version)"
fi
case "$TAG" in
  v*) ;;
  *) TAG="v$TAG" ;;
esac

TARGET="${TARGET:-${2:-}}"
if [ -z "$TARGET" ]; then
  TARGET="$(rustc -vV | sed -n 's/^host: //p')"
fi
if [ -z "$TARGET" ]; then
  echo "package-release.sh: could not determine Rust host target" >&2
  exit 1
fi

case "$TARGET" in
  x86_64-unknown-linux-gnu)
    BIN_NAME="pdf2epub-rs"
    LIB_NAME="libpdfium.so"
    ARCHIVE_EXT="tar.gz"
    DEFAULT_ASSET="pdfium-linux-x64.tgz"
    ;;
  aarch64-apple-darwin)
    BIN_NAME="pdf2epub-rs"
    LIB_NAME="libpdfium.dylib"
    ARCHIVE_EXT="tar.gz"
    DEFAULT_ASSET="pdfium-mac-arm64.tgz"
    ;;
  x86_64-apple-darwin)
    BIN_NAME="pdf2epub-rs"
    LIB_NAME="libpdfium.dylib"
    ARCHIVE_EXT="tar.gz"
    DEFAULT_ASSET="pdfium-mac-x64.tgz"
    ;;
  x86_64-pc-windows-msvc)
    BIN_NAME="pdf2epub-rs.exe"
    LIB_NAME="pdfium.dll"
    ARCHIVE_EXT="zip"
    DEFAULT_ASSET="pdfium-win-x64.tgz"
    ;;
  *)
    echo "package-release.sh: unsupported target: $TARGET" >&2
    exit 1
    ;;
esac

create_zip() {
  local parent="$1" folder="$2" archive="$3"
  if command -v zip >/dev/null 2>&1; then
    (cd "$parent" && zip -q -r "$archive" "$folder")
    return 0
  fi
  if command -v 7z >/dev/null 2>&1; then
    local archive_arg="$archive"
    if command -v cygpath >/dev/null 2>&1; then
      archive_arg="$(cygpath -w "$archive")"
    fi
    (cd "$parent" && 7z a -tzip "$archive_arg" "$folder" >/dev/null)
    return 0
  fi
  if [ -x "/c/Program Files/7-Zip/7z.exe" ]; then
    local archive_arg="$archive"
    if command -v cygpath >/dev/null 2>&1; then
      archive_arg="$(cygpath -w "$archive")"
    fi
    (cd "$parent" && "/c/Program Files/7-Zip/7z.exe" a -tzip "$archive_arg" "$folder" >/dev/null)
    return 0
  fi
  local py=""
  if command -v python3 >/dev/null 2>&1; then
    py="python3"
  elif command -v python >/dev/null 2>&1; then
    py="python"
  fi
  if [ -n "$py" ]; then
    "$py" - "$parent" "$folder" "$archive" <<'PY'
import os
import sys
import zipfile

parent, folder, archive = sys.argv[1:4]
root = os.path.join(parent, folder)
with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zf:
    for base, dirs, files in os.walk(root):
        dirs.sort()
        files.sort()
        for name in files:
            full = os.path.join(base, name)
            arc = os.path.relpath(full, parent).replace(os.sep, "/")
            zf.write(full, arc)
PY
    return 0
  fi
  if [ -x /c/Windows/System32/tar.exe ]; then
    local archive_arg="$archive" parent_arg="$parent"
    if command -v cygpath >/dev/null 2>&1; then
      archive_arg="$(cygpath -w "$archive")"
      parent_arg="$(cygpath -w "$parent")"
    fi
    /c/Windows/System32/tar.exe -a -c -f "$archive_arg" -C "$parent_arg" "$folder"
    return 0
  fi
  local psh=""
  if command -v pwsh >/dev/null 2>&1; then
    psh="pwsh"
  elif command -v powershell >/dev/null 2>&1; then
    psh="powershell"
  fi
  if [ -n "$psh" ]; then
    local parent_win="$parent"
    if command -v cygpath >/dev/null 2>&1; then
      parent_win="$(cygpath -w "$parent")"
    fi
    PKG_PARENT="$parent_win" PKG_FOLDER="$folder" PKG_ARCHIVE="$archive" \
      "$psh" -NoProfile -Command 'Compress-Archive -Path (Join-Path $env:PKG_PARENT $env:PKG_FOLDER) -DestinationPath $env:PKG_ARCHIVE -Force'
    return 0
  fi
  echo "package-release.sh: no zip creator found (need zip, 7z, python3, or bsdtar)" >&2
  return 1
}

hash_file() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print $1}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$file" | awk '{print $NF}'
  else
    echo "package-release.sh: no SHA-256 tool found (need sha256sum, shasum, or openssl)" >&2
    return 1
  fi
}

if [ "${SKIP_BUILD:-0}" != "1" ]; then
  cargo build --release --locked --target "$TARGET"
fi

BIN_PATH="${CARGO_TARGET_DIR:-$REPO_ROOT/target}/$TARGET/release/$BIN_NAME"
if [ ! -f "$BIN_PATH" ]; then
  echo "package-release.sh: built binary not found: $BIN_PATH" >&2
  exit 1
fi

LIB_PATH="$REPO_ROOT/vendor/pdfium/lib/$LIB_NAME"
if [ ! -f "$LIB_PATH" ]; then
  echo "package-release.sh: PDFium library not found at $LIB_PATH; fetching..." >&2
  PDFIUM_ASSET="${PDFIUM_ASSET:-$DEFAULT_ASSET}" bash "$REPO_ROOT/scripts/fetch-pdfium.sh"
fi
if [ ! -f "$LIB_PATH" ]; then
  echo "package-release.sh: PDFium library missing after fetch: $LIB_PATH" >&2
  exit 1
fi

FOLDER="pdf2epub-rs-${TAG}-${TARGET}"
ARCHIVE_NAME="${FOLDER}.${ARCHIVE_EXT}"
ARCHIVE_PATH="$DIST_DIR/$ARCHIVE_NAME"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
STAGE="$tmp/$FOLDER"
mkdir -p "$STAGE/examples/ai-command"

cp "$BIN_PATH" "$STAGE/$BIN_NAME"
chmod 755 "$STAGE/$BIN_NAME"
cp "$LIB_PATH" "$STAGE/$LIB_NAME"
chmod 755 "$STAGE/$LIB_NAME"
for doc in README.md LICENSE LICENSE-PDFIUM LICENSE-PDFIUM-BINARIES THIRD_PARTY_NOTICES.md; do
  cp "$REPO_ROOT/$doc" "$STAGE/$doc"
done
cp -R "$REPO_ROOT/examples/ai-command/." "$STAGE/examples/ai-command/"
chmod 755 "$STAGE/examples/ai-command/tesseract-ocr.sh" "$STAGE/examples/ai-command/ai-vision.py"

mkdir -p "$DIST_DIR"
rm -f "$ARCHIVE_PATH"
if [ "$ARCHIVE_EXT" = "tar.gz" ]; then
  tar -czf "$ARCHIVE_PATH" -C "$tmp" "$FOLDER"
else
  create_zip "$tmp" "$FOLDER" "$ARCHIVE_PATH"
fi

(
  cd "$DIST_DIR"
  : > SHA256SUMS.tmp
  for f in *.tar.gz *.zip; do
    [ -f "$f" ] || continue
    printf '%s  %s\n' "$(hash_file "$f")" "$f" >> SHA256SUMS.tmp
  done
  LC_ALL=C sort -k2 SHA256SUMS.tmp > SHA256SUMS
  rm -f SHA256SUMS.tmp
)

echo "Built $ARCHIVE_PATH" >&2
echo "Wrote $DIST_DIR/SHA256SUMS" >&2
