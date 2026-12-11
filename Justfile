[windows]
set shell := ["bash", "-cu"]

# Run clients and headless snapshot loops (`just run`).
mod run 'just/run.just'

# Manage the local claveso-server instance (`just dev`).
mod dev 'just/dev.just'

# Package release archives, bundles, and app icons (`just dist`).
mod dist 'just/dist.just'

# Cut releases, preview changelogs, and update workflows (`just release`).
mod release 'just/release.just'

# List commands.
[default]
[private]
help:
    @{{ just_executable() }} --list

# Install tools and this clone's git hooks.
[group('setup')]
setup:
    mise install
    hk install --mise

# Format Rust, TOML, and Justfile sources.
[group('check')]
fmt:
    cargo fmt --all
    taplo fmt
    for f in Justfile just/*.just; do "{{ just_executable() }}" --fmt --justfile "$f"; done

# Fail if rustfmt, taplo, or just --fmt would change a file. Does not write.
[group('check')]
fmt-check:
    cargo fmt --all -- --check
    taplo fmt --check
    for f in Justfile just/*.just; do "{{ just_executable() }}" --fmt --check --justfile "$f"; done

# Clippy, workflow, Justfile, and shell lint. A warning is an error.
[group('check')]
lint:
    cargo clippy --all-targets --all-features -- -D warnings
    jactionlint
    zizmor --offline .github
    shellcheck scripts/*.sh
    for f in Justfile just/*.just; do just-lsp analyze "$f"; done

# Spell-check sources, comments, and identifiers.
[group('check')]
spell:
    typos

# Detect unused dependencies across the workspace.
[group('check')]
unused-deps:
    cargo shear

# Fail if the Rune pin, its patches, or Cargo.lock drift from `.rune-pin.json`.
[group('check')]
pins-check:
    rune check --pins-only

# Unit, integration (via nextest), doc, and release script tests.
[group('check')]
test:
    cargo nextest run --all-targets --all-features
    cargo test --doc --all-features
    bash scripts/release-version.test.sh

# Coverage report via cargo-llvm-cov. Pass a minimum line percentage to enforce it.
[group('check')]
cov min="0":
    cargo llvm-cov nextest --all-features --workspace --fail-under-lines "{{ min }}"

# Mutation testing (slow; not part of `just ci`).
[group('check')]
[positional-arguments]
mutants *args:
    cargo mutants "$@"

# Build every target and feature.
[group('check')]
build:
    cargo build --all-targets --all-features

# API docs, without dependencies. A warning is an error.
[env("RUSTDOCFLAGS", "-D warnings")]
[group('check')]
doc:
    cargo doc --no-deps --all-features

# RustSec advisories and dependency policy (license, ban, source).
[group('check')]
audit:
    cargo audit
    cargo deny check

# Regenerate the bundled third-party license listing.
[group('check')]
licenses:
    cargo about generate about.hbs -o THIRD_PARTY_LICENSES.html
    perl -pi -e 's/\r//g' THIRD_PARTY_LICENSES.html

# Fail if the bundled third-party license listing is stale.
[group('check')]
[script("bash", "-euo", "pipefail")]
licenses-check:
    cargo about generate about.hbs -o target/THIRD_PARTY_LICENSES.html
    perl -pi -e 's/\r//g' target/THIRD_PARTY_LICENSES.html
    cmp -s target/THIRD_PARTY_LICENSES.html THIRD_PARTY_LICENSES.html || {
        echo "THIRD_PARTY_LICENSES.html is stale: run just licenses" >&2
        exit 1
    }

# Fast pre-commit checks. Does not run tests or the audit.
[group('ci')]
pre-commit: fmt-check lint spell

# Required gate. pre-push runs this recipe and nothing else.
[group('ci')]
ci: fmt-check lint spell unused-deps pins-check test build licenses-check doc audit
