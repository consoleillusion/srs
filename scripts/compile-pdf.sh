#!/bin/sh
# Builds the design as a light-mode and a dark-mode PDF from design/index.typ:
#   scripts/compile-pdf.sh [output folder]      (default: dist)
# The names come from the design title in design/index.md: <title>.pdf and
# <title>-dark.pdf. The fonts in design/fonts are always used. SRS_FONT_PATH
# names a folder of extra fonts, and TYPST_PACKAGE_PATH a folder of local
# Typst packages.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-"$root/dist"}
mkdir -p "$out"
if ! command -v typst >/dev/null 2>&1; then
  echo "typst is not installed. Install it from https://typst.app/open-source/" >&2
  exit 1
fi
title=$(sed -n 's/^# *//p' "$root/design/index.md" | head -n 1 | tr 'A-Z ' 'a-z-')
set -- --root "$root" --font-path "$root/design/fonts" --input "cover=$([ -f "$root/design/cover_image.png" ] && echo yes || echo no)" \
  --input "part-image=$([ -f "$root/design/part_image.png" ] && echo yes || echo no)"
fonts=${SRS_FONT_PATH:-$HOME/.local/share/fonts/srs-brand}
[ -d "$fonts" ] && set -- "$@" --font-path "$fonts"
[ -n "${TYPST_PACKAGE_PATH:-}" ] && set -- "$@" --package-path "$TYPST_PACKAGE_PATH"
typst compile "$@" --input mode=light "$root/design/index.typ" "$out/$title.pdf"
typst compile "$@" --input mode=dark "$root/design/index.typ" "$out/$title-dark.pdf"
echo "Wrote $out/$title.pdf and $out/$title-dark.pdf"
