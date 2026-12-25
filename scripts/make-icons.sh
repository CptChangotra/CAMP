#!/bin/bash
# Turn assets/icon.svg into the formats each system wants.
# Needs macOS (iconutil), rsvg-convert and ImageMagick (convert).
set -euo pipefail
cd "$(dirname "$0")/../assets"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/CAMP.iconset"
for s in 16 32 64 128 256 512 1024; do rsvg-convert -w $s -h $s icon.svg -o "$tmp/$s.png"; done
for s in 16 32 128 256 512; do
  cp "$tmp/$s.png" "$tmp/CAMP.iconset/icon_${s}x$s.png"
  cp "$tmp/$((s * 2)).png" "$tmp/CAMP.iconset/icon_${s}x$s@2x.png"
done
iconutil -c icns "$tmp/CAMP.iconset" -o CAMP.icns
convert "$tmp"/{16,32,64,128,256}.png icon.ico
cp "$tmp/256.png" icon.png
