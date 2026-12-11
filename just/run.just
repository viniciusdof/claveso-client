[windows]
set shell := ["bash", "-cu"]
set working-directory := '..'

# List run targets.
[default]
[private]
help:
    @{{ just_executable() }} --list run

# Run the TUI client.
[positional-arguments]
tui *args:
    cargo run -p claveso-tui -- "$@"

# Run the Rune desktop client.
[positional-arguments]
desktop *args:
    cargo run -p claveso-desktop -- "$@"

# Live-edit the Rune desktop client; pass `--scene NAME` after `--` to boot on fake data.
[positional-arguments]
dev *args:
    rune dev --manifest-path crates/claveso-desktop/Cargo.toml "$@"

# Headless live loop on a fake-data scene: every hot patch rewrites target/snaps/live.png (+ .json tree).
dev-snap scene="home":
    mkdir -p "{{ justfile_directory() }}/target/snaps"
    rune dev --manifest-path crates/claveso-desktop/Cargo.toml --no-interactive -- --scene "{{ scene }}" --snap-on-patch "{{ justfile_directory() }}/target/snaps/live.png"

# Render a fake-data scene of the Rune desktop client to a PNG (scenes live in crates/claveso-desktop/src/scenes.rs).
[positional-arguments]
[script("bash", "-euo", "pipefail")]
snap scene="home" out="target/snaps/home.png" *args:
    scene=$1
    out=$2
    shift 2
    mkdir -p "$(dirname "$out")"
    cargo run -q -p claveso-desktop --features scenes -- --scene "$scene" --snap "$out" --settle --size 1440x900 --scale 1 "$@"
