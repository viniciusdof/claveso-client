[windows]
set shell := ["bash", "-cu"]
set working-directory := '..'

# List distribution and packaging targets.
[default]
[private]
help:
    @{{ just_executable() }} --list dist

# Build and package claveso-tui for the host Linux architecture into dist/.
[linux]
tui:
    cargo build --release --locked -p claveso-tui
    scripts/package.sh target/release/claveso-tui "linux-{{ if arch() == 'x86_64' { 'amd64' } else if arch() == 'aarch64' { 'arm64' } else { arch() } }}" dist

# Build and ad-hoc sign an Apple Silicon claveso-tui archive in dist/.
[env("MACOSX_DEPLOYMENT_TARGET", "13.0")]
[macos]
tui:
    cargo build --release --locked -p claveso-tui --target aarch64-apple-darwin
    codesign --force --sign - target/aarch64-apple-darwin/release/claveso-tui
    scripts/package.sh target/aarch64-apple-darwin/release/claveso-tui darwin-arm64 dist

# Build and package a portable claveso-tui archive in dist/claveso-tui-windows-amd64.zip.
[windows]
tui:
    cargo build --release --locked -p claveso-tui --target x86_64-pc-windows-msvc
    scripts/package.sh target/x86_64-pc-windows-msvc/release/claveso-tui.exe windows-amd64 dist

# Build a Linux AppImage of claveso-desktop for the host architecture in dist/.
[linux]
desktop:
    scripts/bundle.sh linux

# Build an ad-hoc signed Apple Silicon claveso.app in dist/claveso-darwin-arm64.dmg.
[macos]
desktop:
    scripts/bundle.sh macos

# Build a portable claveso-desktop archive in dist/claveso-windows-amd64.zip.
[windows]
desktop:
    scripts/bundle.sh windows

# Render the committed app icons (.icns, .png, .ico) from packaging/icons/claveso.svg.
[macos]
icons:
    scripts/icons.sh
