# List commands.
[default]
help:
    @just --list

# Install tools and this clone's git hooks.
setup:
    mise install
    hk install --mise

# Format Rust and TOML sources.
fmt:
    cargo fmt --all
    taplo fmt

# Fail if rustfmt or taplo would change a file. Does not write.
fmt-check:
    cargo fmt --all -- --check
    taplo fmt --check

# Clippy, workflow and shell lint. A warning is an error.
lint:
    cargo clippy --all-targets --all-features -- -D warnings
    jactionlint
    zizmor --offline .github
    shellcheck scripts/*.sh

# Regenerate the bundled third-party license listing.
licenses:
    cargo about generate about.hbs -o THIRD_PARTY_LICENSES.html
    perl -pi -e 's/\r//g' THIRD_PARTY_LICENSES.html

# Fail if the bundled third-party license listing is stale.
licenses-check:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo about generate about.hbs -o target/THIRD_PARTY_LICENSES.html
    perl -pi -e 's/\r//g' target/THIRD_PARTY_LICENSES.html
    cmp -s target/THIRD_PARTY_LICENSES.html THIRD_PARTY_LICENSES.html || {
        echo "THIRD_PARTY_LICENSES.html is stale: run just licenses" >&2
        exit 1
    }

# Spell-check sources, comments, and identifiers.
spell:
    typos

# Detect unused dependencies across the workspace.
unused-deps:
    cargo shear

# Unit, integration (via nextest), doc, and release script tests.
test:
    cargo nextest run --all-targets --all-features
    cargo test --doc --all-features
    scripts/release-version.test.sh

# Coverage report via cargo-llvm-cov. Pass a minimum line percentage to enforce it.
cov min="0":
    cargo llvm-cov nextest --all-features --workspace --fail-under-lines {{min}}

# Mutation testing (slow; not part of `just ci`).
mutants *args:
    cargo mutants {{args}}

# Build every target and feature.
build:
    cargo build --all-targets --all-features

# Run the TUI client.
run *args:
    cargo run -p claveso-tui -- {{args}}

# Run the Rune desktop client.
run-app *args:
    cargo run -p claveso-app -- {{args}}

# Live-edit the Rune desktop client; pass `--scene NAME` after `--` to boot on fake data.
dev-app *args:
    rune dev --manifest-path crates/claveso-app/Cargo.toml {{args}}

# Headless live loop on a fake-data scene: every hot patch rewrites target/snaps/live.png (+ .json tree).
dev-app-snap scene="home":
    mkdir -p "{{justfile_directory()}}/target/snaps"
    rune dev --manifest-path crates/claveso-app/Cargo.toml --no-interactive -- --scene {{scene}} --snap-on-patch "{{justfile_directory()}}/target/snaps/live.png"

# Render a fake-data scene of the Rune desktop client to a PNG (scenes live in crates/claveso-app/src/scenes.rs).
snap-app scene="home" out="target/snaps/home.png" *args:
    mkdir -p "$(dirname '{{out}}')"
    cargo run -q -p claveso-app --features scenes -- --scene {{scene}} --snap {{out}} --settle --size 1440x900 --scale 1 {{args}}

# Start ../claveso-server in the background for manual live checks, waiting until it is ready.
server:
    pitchfork start server

# Stop every background service of this project.
server-stop:
    pitchfork stop --local

# Follow the local server logs.
server-logs:
    pitchfork logs server --tail

# API docs, without dependencies. A warning is an error.
[env("RUSTDOCFLAGS", "-D warnings")]
doc:
    cargo doc --no-deps --all-features

# RustSec advisories and dependency policy (license, ban, source).
audit:
    cargo audit
    cargo deny check

# Fast pre-commit checks. Does not run tests or the audit.
pre-commit: fmt-check lint spell

# Required gate. pre-push runs this recipe and nothing else.
ci: fmt-check lint spell unused-deps test build licenses-check doc audit

# Preview the notes of the unreleased commits. Writes nothing.
changelog:
    git cliff --unreleased --strip header

# Push `release/vX.Y.Z` from origin/main (version from git-cliff unless given); CI opens the release PR.
release-pr version="":
    #!/usr/bin/env bash
    set -euo pipefail
    git fetch --quiet --tags --force origin main
    if [ "$(git branch --show-current)" != "main" ]; then
        echo "release from main" >&2
        exit 1
    fi
    if [ -n "$(git status --porcelain)" ]; then
        echo "the working tree is not clean" >&2
        exit 1
    fi
    if [ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]; then
        echo "main is not at origin/main" >&2
        exit 1
    fi
    version="{{version}}"
    if [ -z "$version" ]; then
        version="$(git cliff --bumped-version 2>/dev/null)"
    fi
    tag="v${version#v}"
    scripts/release-version.sh new "$tag"
    git cliff --unreleased --tag "$tag" --strip header
    read -r -p "Open the release PR for $tag? [y/N] " answer
    [ "$answer" = "y" ] || exit 1
    git push --force origin "origin/main:refs/heads/release/$tag"

# Move pinned GitHub Actions to their latest release allowed by .github/jactionlint.yaml.
actions-update:
    GITHUB_TOKEN="${GITHUB_TOKEN:-$(gh auth token)}" jactionlint update --apply

# Check that a tag matches the Cargo.toml and Cargo.lock versions.
release-check tag:
    scripts/release-version.sh check {{tag}}

# Build a release binary and package it like CI does into dist/.
package:
    cargo build --release --locked -p claveso-tui
    scripts/package.sh target/release/claveso-tui "$(uname -s | tr A-Z a-z)-$(uname -m | sed 's/x86_64/amd64/;s/aarch64/arm64/')" dist

# macOS: a universal, ad-hoc signed claveso-tui archive in dist/.
package-macos:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "$(uname)" != "Darwin" ]; then
        echo "just package-macos needs macOS (lipo, codesign)" >&2
        exit 1
    fi
    # OpenTUI's native archives target macOS 13.
    export MACOSX_DEPLOYMENT_TARGET=13.0
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    x64="{{justfile_directory()}}/target/opentui-x64"
    MISE_DATA_DIR="$x64" MISE_ARCH=x64 mise install github:anomalyco/opentui
    OPENTUI_LIB_DIR="$(MISE_DATA_DIR="$x64" MISE_ARCH=x64 mise where github:anomalyco/opentui)" \
        cargo build --release --locked -p claveso-tui --target x86_64-apple-darwin
    cargo build --release --locked -p claveso-tui --target aarch64-apple-darwin
    bin=target/universal-apple-darwin/release/claveso-tui
    mkdir -p "$(dirname "$bin")"
    lipo -create -output "$bin" \
        target/aarch64-apple-darwin/release/claveso-tui target/x86_64-apple-darwin/release/claveso-tui
    codesign --force --sign - "$bin"
    scripts/package.sh "$bin" darwin-universal dist

# Render the committed app icons from packaging/icons/claveso.svg (macOS: sips, iconutil).
icons:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "$(uname)" != "Darwin" ]; then
        echo "just icons needs macOS (sips, iconutil); the rendered icons are committed" >&2
        exit 1
    fi
    cd packaging/icons
    tmp="$(mktemp -d)"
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

[private]
bundle-licenses dir:
    mkdir -p "{{dir}}"
    cp LICENSE THIRD_PARTY_LICENSES.html crates/claveso-app/assets/fonts/*-OFL.txt "{{dir}}/"
    cp packaging/icons/README.md "{{dir}}/ICON-LICENSE.md"

# macOS: a universal, ad-hoc signed claveso.app in dist/claveso-darwin-universal.dmg.
bundle-macos:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "$(uname)" != "Darwin" ]; then
        echo "just bundle-macos needs macOS (lipo, codesign, hdiutil)" >&2
        exit 1
    fi
    version="$(cargo pkgid -p claveso-app | sed 's/.*[#@]//')"
    export MACOSX_DEPLOYMENT_TARGET=13.0
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    for target in aarch64-apple-darwin x86_64-apple-darwin; do
        cargo build --release --locked -p claveso-app --target "$target"
    done
    stage="$(mktemp -d)"
    trap 'rm -rf "$stage"' EXIT
    app="$stage/claveso.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    lipo -create -output "$app/Contents/MacOS/claveso-app" \
        target/aarch64-apple-darwin/release/claveso-app target/x86_64-apple-darwin/release/claveso-app
    sed "s/@VERSION@/${version%%-*}/g" packaging/macos/Info.plist >"$app/Contents/Info.plist"
    cp packaging/icons/claveso.icns "$app/Contents/Resources/"
    just bundle-licenses "$app/Contents/Resources/licenses"
    codesign --force --sign - "$app"
    ln -s /Applications "$stage/Applications"
    mkdir -p dist
    hdiutil create -volname claveso -srcfolder "$stage" -ov -format UDZO dist/claveso-darwin-universal.dmg
    (cd dist && shasum -a 256 claveso-darwin-universal.dmg >claveso-darwin-universal.dmg.sha256)

linuxdeploy_ref := "1-alpha-20251107-1"
linuxdeploy_sha256_x86_64 := "c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d"
linuxdeploy_sha256_aarch64 := "620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff"

# Linux: an AppImage of claveso-app for the host architecture in dist/.
bundle-linux:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "$(uname)" != "Linux" ]; then
        echo "just bundle-linux needs Linux" >&2
        exit 1
    fi
    arch="$(uname -m)"
    case "$arch" in
        x86_64) platform=linux-amd64 sha256="{{linuxdeploy_sha256_x86_64}}" ;;
        aarch64) platform=linux-arm64 sha256="{{linuxdeploy_sha256_aarch64}}" ;;
        *) echo "no linuxdeploy checksum for $arch" >&2; exit 1 ;;
    esac
    cargo build --release --locked -p claveso-app
    tool="target/linuxdeploy/{{linuxdeploy_ref}}/linuxdeploy-$arch.AppImage"
    if [ ! -x "$tool" ]; then
        mkdir -p "$(dirname "$tool")"
        curl -fsSL -o "$tool.part" \
            "https://github.com/linuxdeploy/linuxdeploy/releases/download/{{linuxdeploy_ref}}/linuxdeploy-$arch.AppImage"
        echo "$sha256  $tool.part" | sha256sum -c -
        chmod +x "$tool.part"
        mv "$tool.part" "$tool"
    fi
    appdir="$(mktemp -d)/AppDir"
    trap 'rm -rf "$(dirname "$appdir")"' EXIT
    just bundle-licenses "$appdir/usr/share/doc/claveso"
    mkdir -p dist
    APPIMAGE_EXTRACT_AND_RUN=1 LDAI_OUTPUT="dist/claveso-$platform.AppImage" \
        "$tool" --appdir "$appdir" \
        --executable target/release/claveso-app \
        --desktop-file packaging/linux/claveso.desktop \
        --icon-file packaging/icons/claveso.png \
        --output appimage
    (cd dist && sha256sum "claveso-$platform.AppImage" >"claveso-$platform.AppImage.sha256")
