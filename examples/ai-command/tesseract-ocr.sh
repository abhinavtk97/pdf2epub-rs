#!/usr/bin/env bash
# Sample offline OCR command for pdf2epub-rs --ai-command.
# Usage: tesseract-ocr.sh IMAGE OUT [PAGE]
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "tesseract-ocr.sh: usage: tesseract-ocr.sh IMAGE OUT [PAGE]" >&2
    exit 2
fi

image=$1
out=$2
page=${3:-}

if [ ! -f "$image" ]; then
    echo "tesseract-ocr.sh: image file not found: $image" >&2
    exit 2
fi

if ! command -v tesseract >/dev/null 2>&1; then
    echo "tesseract-ocr.sh: tesseract not found on PATH (install tesseract-ocr or choose another --ai-command)" >&2
    exit 127
fi

args=("$image" "stdout")
if [ -n "${TESSERACT_LANG:-}" ]; then
    args+=(-l "$TESSERACT_LANG")
fi

if ! tesseract "${args[@]}" > "$out"; then
    echo "tesseract-ocr.sh: tesseract failed for page ${page:-?} (image: $image)" >&2
    exit 1
fi
