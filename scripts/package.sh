#!/usr/bin/env bash
# Usage: package.sh <binary> <platform> [out-dir]
set -euo pipefail

binary=${1:?usage: package.sh <binary> <platform> [out-dir]}
platform=${2:?usage: package.sh <binary> <platform> [out-dir]}
out=${3:-dist}
root=$(cd "$(dirname "$0")/.." && pwd)
name="claveso-tui-$platform"
opentui=${OPENTUI_LIB_DIR:?OPENTUI_LIB_DIR must name the OpenTUI native bundle linked into the binary}

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/licenses/opentui" "$out"

install -m 0755 "$binary" "$stage/$name/claveso-tui"
cp "$root/LICENSE" "$root/THIRD_PARTY_LICENSES.html" "$stage/$name/"
cp "$opentui"/LICENSE* "$opentui"/AUTHORS-* "$opentui"/PATENTS-* "$opentui"/FFMPEG-SOURCE.md "$stage/$name/licenses/opentui/"

tar -czf "$out/$name.tar.gz" -C "$stage" "$name"
(cd "$out" && shasum -a 256 "$name.tar.gz" >"$name.tar.gz.sha256")
echo "$out/$name.tar.gz"
