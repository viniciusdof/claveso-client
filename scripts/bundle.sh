#!/usr/bin/env bash
# Usage: bundle.sh macos|linux|windows
set -euo pipefail

target=${1:?usage: bundle.sh macos|linux|windows}
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

linuxdeploy_ref="1-alpha-20251107-1"
linuxdeploy_sha256_x86_64="c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d"
linuxdeploy_sha256_aarch64="620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff"

stage=""
cleanup() {
    [ -n "$stage" ] && rm -rf "$stage"
}
trap cleanup EXIT

bundle_licenses() {
    local dir=$1
    mkdir -p "$dir"
    cp "$root/LICENSE" "$root/THIRD_PARTY_LICENSES.html" "$root"/crates/claveso-desktop/assets/fonts/*-OFL.txt "$dir/"
    cp "$root/packaging/icons/README.md" "$dir/ICON-LICENSE.md"
}

bundle_macos() {
    local version app
    version=$(cargo pkgid -p claveso-desktop | sed 's/.*[#@]//')
    export MACOSX_DEPLOYMENT_TARGET=13.0
    cargo build --release --locked -p claveso-desktop --target aarch64-apple-darwin
    stage=$(mktemp -d)
    app="$stage/claveso.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp target/aarch64-apple-darwin/release/claveso-desktop "$app/Contents/MacOS/claveso-desktop"
    sed "s/@VERSION@/${version%%-*}/g" packaging/macos/Info.plist >"$app/Contents/Info.plist"
    cp packaging/icons/claveso.icns "$app/Contents/Resources/"
    bundle_licenses "$app/Contents/Resources/licenses"
    codesign --force --sign - "$app"
    ln -s /Applications "$stage/Applications"
    mkdir -p dist
    hdiutil create -volname claveso -srcfolder "$stage" -ov -format UDZO dist/claveso-darwin-arm64.dmg
    (cd dist && shasum -a 256 claveso-darwin-arm64.dmg >claveso-darwin-arm64.dmg.sha256)
}

bundle_linux() {
    local arch platform sha256 tool appdir
    arch=$(uname -m)
    case "$arch" in
        x86_64) platform=linux-amd64 sha256=$linuxdeploy_sha256_x86_64 ;;
        aarch64) platform=linux-arm64 sha256=$linuxdeploy_sha256_aarch64 ;;
        *) echo "no linuxdeploy checksum for $arch" >&2; exit 1 ;;
    esac
    cargo build --release --locked -p claveso-desktop
    tool="target/linuxdeploy/$linuxdeploy_ref/linuxdeploy-$arch.AppImage"
    if [ ! -x "$tool" ]; then
        mkdir -p "$(dirname "$tool")"
        curl -fsSL -o "$tool.part" \
            "https://github.com/linuxdeploy/linuxdeploy/releases/download/$linuxdeploy_ref/linuxdeploy-$arch.AppImage"
        echo "$sha256  $tool.part" | sha256sum -c -
        chmod +x "$tool.part"
        mv "$tool.part" "$tool"
    fi
    stage=$(mktemp -d)
    appdir="$stage/AppDir"
    bundle_licenses "$appdir/usr/share/doc/claveso"
    mkdir -p dist
    APPIMAGE_EXTRACT_AND_RUN=1 LDAI_OUTPUT="dist/claveso-$platform.AppImage" \
        "$tool" --appdir "$appdir" \
        --executable target/release/claveso-desktop \
        --desktop-file packaging/linux/claveso.desktop \
        --icon-file packaging/icons/claveso.png \
        --output appimage
    (cd dist && sha256sum "claveso-$platform.AppImage" >"claveso-$platform.AppImage.sha256")
}

bundle_windows() {
    local name src_win dst_win
    cargo build --release --locked -p claveso-desktop --target x86_64-pc-windows-msvc
    stage=$(mktemp -d)
    name="claveso-windows-amd64"
    mkdir -p "$stage/$name" dist
    cp target/x86_64-pc-windows-msvc/release/claveso-desktop.exe "$stage/$name/claveso-desktop.exe"
    bundle_licenses "$stage/$name/licenses"
    src_win=$(cygpath -w "$stage/$name")
    dst_win=$(cygpath -w "$(cd dist && pwd)/$name.zip")
    SRC_WIN="$src_win" DST_WIN="$dst_win" powershell.exe -NoProfile -Command "Compress-Archive -LiteralPath \$env:SRC_WIN -DestinationPath \$env:DST_WIN -Force"
    (cd dist && sha256sum "$name.zip" >"$name.zip.sha256")
}

case "$target" in
    macos) bundle_macos ;;
    linux) bundle_linux ;;
    windows) bundle_windows ;;
    *) echo "unknown bundle target: $target (expected macos, linux, windows)" >&2; exit 1 ;;
esac
