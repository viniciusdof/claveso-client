# Changelog

All notable changes to this project are documented in this file.

## [0.1.0] - 2026-12-20

### Added

- Persist user settings and show client/server versions (35a8bfa)
- Paginate library lists and follow pages automatically (d0d6cf1)
- Complete config.toml settings, explicit secrets backend, output device picker, and cache controls (92d8308)
- Decode audio on a dedicated thread and move the metadata cache to cache_dir (68a6077)
- Move to claveso-server 0.0.3 and adopt its new catalog data (69d6382)
- Add favorites, filters, genres, and track browsing (92a240b)
- **i18n:** Translate the TUI and desktop clients with rust-i18n (cebf47a)
- Add waveform seek bar with an opt-out setting (e608664)
- **desktop:** Add smart playlist editor (390b00d)
- Add TUI smart playlists, harden playback and sync (d164297)
- Add Jam sessions to core, desktop, and TUI (fd04d53)
- Adopt claveso-server 0.1.0 compatibility (1d998f5)
- Add related catalog sections (e5eab69)
- Add autoplay queue action (8dafcf3)
- Add M3U playlist import and export (faa8a9e)
- Add artist images (7cfe70b)
- Add automatic audio quality and artist image coverage (abc0f07)
- Add account links and refresh missing details (c819bc6)

### Fixed

- **audio:** Support seeking streams larger than 64 MB (3590bc3)
- **deps:** Bump ab_glyph to 0.2.33 for owned_ttf_parser 0.25.3 (8d2a848)
- **core:** Keep unsent history and drop only rejected entries (15edd9b)

### Changed

- Rename claveso-app to claveso-desktop (44d173e)
- **core:** Split actor and ports by domain (cc484b2)
- **ci:** Run packaging beside check and build both artifacts per runner (7a62998)
- Split core and audio modules and shrink the public API (64bfdf3)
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
