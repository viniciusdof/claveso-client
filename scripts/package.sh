#!/usr/bin/env bash
# Usage: package.sh <binary> <platform> [out-dir]
set -euo pipefail

binary=${1:?usage: package.sh <binary> <platform> [out-dir]}
platform=${2:?usage: package.sh <binary> <platform> [out-dir]}
out=${3:-dist}
root=$(cd "$(dirname "$0")/.." && pwd)
name="claveso-tui-$platform"
opentui=${OPENTUI_LIB_DIR:?OPENTUI_LIB_DIR must name the OpenTUI native bundle linked into the binary}
if command -v cygpath >/dev/null 2>&1; then
    opentui=$(cygpath -u "$opentui")
fi

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" >"$1.sha256"
    else
        shasum -a 256 "$1" >"$1.sha256"
    fi
}

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/licenses/opentui" "$out"

if [[ $platform == windows-* ]]; then
    cp "$binary" "$stage/$name/claveso-tui.exe"
else
    install -m 0755 "$binary" "$stage/$name/claveso-tui"
fi
cp "$root/LICENSE" "$root/THIRD_PARTY_LICENSES.html" "$stage/$name/"
cp "$opentui"/LICENSE* "$opentui"/AUTHORS-* "$opentui"/PATENTS-* "$opentui"/FFMPEG-SOURCE.md "$stage/$name/licenses/opentui/"

if [[ $platform == windows-* ]]; then
    out_abs=$(cd "$out" && pwd)
    src_win=$(cygpath -w "$stage/$name")
    dst_win=$(cygpath -w "$out_abs/$name.zip")
    SRC_WIN="$src_win" DST_WIN="$dst_win" powershell.exe -NoProfile -Command "Compress-Archive -LiteralPath \$env:SRC_WIN -DestinationPath \$env:DST_WIN -Force"
    (cd "$out" && sha256_file "$name.zip")
    echo "$out/$name.zip"
else
    tar -czf "$out/$name.tar.gz" -C "$stage" "$name"
    (cd "$out" && sha256_file "$name.tar.gz")
    echo "$out/$name.tar.gz"
fi
