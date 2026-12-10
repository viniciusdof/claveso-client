# Changelog

All notable changes to this project are documented in this file.

## [0.0.2] - 2026-12-10

### Added

- Add Windows desktop and TUI support with modular packaging (5398c17)

### Fixed

- **app:** Improve album scroll, compact layout, and popovers (efaeb01)
- **platform:** Satisfy Windows clippy pedantic lints (9f6e518)
## [0.0.1] - 2026-12-09

### Added

- Initialize Rust workspace and development tooling (8e3b4fe)
- **core:** Scaffold workspace crates and core contracts (7afa885)
- **core:** Implement local store, Connect orchestrator, and platform adapters (f9bab50)
- **audio:** Implement Symphonia, Opus, and lock-free cpal playback engine (281f576)
- **tui:** Implement OpenTUI client and playlist revision handling (1f89e17)
- Add Rune desktop client, shared core helpers, and modular TUI (dfb1458)
- **release:** Package claveso-app as AppImage and DMG (9ef175b)
- **release:** Drop the macOS universal build (ec6a6b0)
- **platform:** Install opt-in file logging in both frontends (f061ce2)

### Fixed

- **core:** Stop dropping request results under snapshot churn (a42f13f)
- **core:** Move network queries off the actor loop (fd42b1f)
- **audio:** Stop cancelled streams from spinning the decoder (e663a92)
- **audio:** Make pause instant and report buffering during network stalls (8b806a8)
- **audio:** Apply ReplayGain per track at the gapless boundary (fd55379)
- **audio:** Reload the track instead of seeking the next one (840f0e3)
- **audio:** Seek the loaded track in the seek test (20d0da3)
- **release:** Skip mise env export in jobs without opentui (3482212)
- **release:** Install opentui in jobs that run mise shims (d782c28)
