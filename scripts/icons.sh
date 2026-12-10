#!/usr/bin/env bash
# Usage: icons.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root/packaging/icons"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

sips -s format png -z 1024 1024 claveso.svg --out "$tmp/claveso-1024.png" >/dev/null
mkdir "$tmp/claveso.iconset"
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" "$tmp/claveso-1024.png" --out "$tmp/claveso.iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" "$tmp/claveso-1024.png" --out "$tmp/claveso.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$tmp/claveso.iconset" -o claveso.icns
sips -z 512 512 "$tmp/claveso-1024.png" --out claveso.png >/dev/null

for size in 16 32 48 64 128 256; do
    sips -z "$size" "$size" "$tmp/claveso-1024.png" --out "$tmp/ico_${size}.png" >/dev/null
done
python3 "$root/scripts/make-ico.py" "$tmp" claveso.ico
