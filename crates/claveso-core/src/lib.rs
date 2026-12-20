//! UI-agnostic domain core for Claveso clients.

mod actor;
mod clock;
mod command;
mod config;
mod error;
mod event;
mod file;
pub mod format;
mod gateway;
mod handle;
mod history;
pub mod i18n;
mod paging;
mod playback;
mod ports;
mod replay_gain;
mod settings;
pub mod smart;
mod snapshot;
mod storage;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod theme;
pub mod waveform;

rust_i18n::i18n!("locales", fallback = "en");

pub use claveso_sdk::protocol;

/// Playlist helpers shared by frontends and fakes.
pub trait PlaylistExt {
    /// Whether the playlist is synced read-only from a library file.
    fn is_read_only(&self) -> bool;
}

impl PlaylistExt for protocol::Playlist {
    fn is_read_only(&self) -> bool {
        self.source_path.is_some()
    }
}

pub use command::{Command, RequestId, SecretString};
pub use config::{
    AudioQuality, ClientFlavor, CoreConfig, CoreConfigBuilder, MAX_PREAMP_DB, MIN_PREAMP_DB,
    ProfileId, ReplayGainMode, SecretBackend, ServerProfile,
};
pub use error::CoreError;
pub use event::Event;
pub use handle::{Core, CoreHandle, EventSubscription};
pub use paging::{
    LibraryFilter, absorb_page, absorb_search, album_query, artist_query, is_page_complete,
    next_page_offset, next_search_offset, page_query, tracks_query,
};
pub use ports::{
    AudioBackend, AudioEvent, AudioEventSink, AudioSource, AudioStreamReader, CoverPayload,
    GatewayConnect, GatewayFactory, InMemorySecretStore, MediaCommand, MediaCommandSink,
    MediaControls, MediaMetadata, MediaPlaybackState, NoopAudioBackend, NoopMediaControls,
    OutputDevice, OutputKind, PlatformAdapters, PlatformAdaptersBuilder, SecretKey, SecretStore,
    ServerGateway, StreamCancelHook, WakeupCallback,
};
pub use settings::{CACHE_LIMIT_CHOICES_MB, UserSettings};
pub use snapshot::{
    AppSnapshot, AuthState, CacheUsage, ConnectSnapshot, ConnectStatus, LocalPosition, NowPlaying,
    PlaybackLocalState, UiPreferences,
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use claveso_sdk::protocol::Playback;

    use super::*;
    use crate::testing::temp_root;

    fn test_config() -> Result<CoreConfig, CoreError> {
        let root = temp_root("core-unit");
        CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
            .device_name("Test Device")
            .build()
    }

    #[test]
    fn command_debug_redacts_password() -> Result<(), CoreError> {
        let cmd = Command::SignIn {
            profile_id: ProfileId::new("prod")?,
            label: "Prod".to_owned(),
            base_url: "https://music.example.com".to_owned(),
            username: "alice".to_owned(),
            password: SecretString::new("super-secret-password"),
            device_name: None,
        };
        let rendered = format!("{cmd:?}");
        assert!(!rendered.contains("super-secret-password"));
        assert!(rendered.contains("[REDACTED]"));
        Ok(())
    }

    #[test]
    fn profile_id_rejects_empty_traversal_and_delimiters() {
        let too_long = "a".repeat(65);
        for invalid in ["", " ", " home", "../etc", "a/b", "a:tui", &too_long] {
            assert!(
                matches!(ProfileId::new(invalid), Err(CoreError::InvalidConfig(_))),
                "expected ProfileId::new({invalid:?}) to fail"
            );
            let json = format!("\"{invalid}\"");
            assert!(
                serde_json::from_str::<ProfileId>(&json).is_err(),
                "expected serde to reject {invalid:?}"
            );
        }
    }

    #[test]
    fn profile_id_slugify_uses_label_then_url_then_default() -> Result<(), CoreError> {
        assert_eq!(
            ProfileId::slugify("My Home Server!", "")?.as_str(),
            "my-home-server"
        );
        assert_eq!(
            ProfileId::slugify("  ", "http://127.0.0.1:3000")?.as_str(),
            "http-127-0-0-1-3000"
        );
        assert_eq!(ProfileId::slugify("!!!", "")?.as_str(), "default");
        Ok(())
    }

    #[test]
    fn sign_in_form_trims_defaults_label_and_rejects_blanks() -> Result<(), CoreError> {
        let command = Command::sign_in_form(
            " http://127.0.0.1:3000 ",
            " alice ",
            SecretString::new("pw"),
            "  ",
        )?;
        assert!(matches!(
            command,
            Command::SignIn { profile_id, label, base_url, username, .. }
                if profile_id.as_str() == "http-127-0-0-1-3000"
                    && label == "http://127.0.0.1:3000"
                    && base_url == label
                    && username == "alice"
        ));
        assert!(matches!(
            Command::sign_in_form("http://x", "alice", SecretString::new(""), "Home"),
            Err(CoreError::SignInIncomplete)
        ));
        Ok(())
    }

    #[test]
    fn core_config_rejects_blank_device_name_and_non_finite_preamp() {
        let blank = CoreConfig::builder(ClientFlavor::Tui, "/tmp/data", "/tmp/cache")
            .device_name("   ")
            .build();
        assert!(matches!(blank, Err(CoreError::InvalidConfig(_))));

        let nan_preamp = CoreConfig::builder(ClientFlavor::Tui, "/tmp/data", "/tmp/cache")
            .replay_gain(ReplayGainMode::Track, f64::NAN)
            .build();
        assert!(matches!(nan_preamp, Err(CoreError::InvalidConfig(_))));
    }

    #[test]
    fn secret_key_isolates_client_flavors() -> Result<(), CoreError> {
        let profile = ProfileId::new("home-1")?;
        let tui = SecretKey::new(profile.clone(), ClientFlavor::Tui);
        let desktop = SecretKey::new(profile, ClientFlavor::Desktop);
        assert_ne!(tui.as_storage_id(), desktop.as_storage_id());
        assert_eq!(tui.as_storage_id(), "home-1:tui");
        assert_eq!(desktop.as_storage_id(), "home-1:desktop");
        Ok(())
    }

    #[test]
    fn play_here_transfers_only_when_another_device_is_active() {
        let mut snapshot = AppSnapshot::default();
        let device = Some("USB DAC".to_owned());
        assert_eq!(
            snapshot.play_here_commands(device.clone()),
            vec![Command::SetOutputDevice {
                device: device.clone()
            }]
        );

        snapshot.connect.device_id = Some(protocol::Id::from(7));
        snapshot.connect.session.active_device = Some(protocol::Id::from(9));
        assert_eq!(
            snapshot.play_here_commands(device.clone()),
            vec![
                Command::SetOutputDevice {
                    device: device.clone()
                },
                Command::TransferTo {
                    device_id: protocol::Id::from(7)
                },
            ]
        );

        snapshot.connect.session.active_device = Some(protocol::Id::from(7));
        assert_eq!(snapshot.play_here_commands(None).len(), 1);
    }

    #[test]
    fn core_handle_dispatches_updates_and_wakes_ui() -> Result<(), CoreError> {
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_clone = Arc::clone(&wakes);
        let adapters = PlatformAdapters::builder(Arc::new(InMemorySecretStore::default()))
            .on_wake(Arc::new(move || {
                wakes_clone.fetch_add(1, Ordering::SeqCst);
            }))
            .build();

        let core = Core::start_in_memory(test_config()?, adapters)?;
        let events = core.subscribe();
        let target = AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        };

        let _ = core.dispatch(Command::SetAudioQuality {
            quality: target.clone(),
        });

        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while core.snapshot().playback.audio_quality != target
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(core.snapshot().playback.audio_quality, target);
        assert!(wakes.load(Ordering::SeqCst) >= 1);
        assert_eq!(events.try_recv(), None);

        core.shutdown();
        Ok(())
    }

    #[test]
    fn core_handle_reports_validation_auth_and_shutdown_errors() -> Result<(), CoreError> {
        let core = Core::start_in_memory(
            test_config()?,
            PlatformAdapters::builder(Arc::new(InMemorySecretStore::default())).build(),
        )?;
        let events = core.subscribe();

        let invalid_req = core.dispatch(Command::SetReplayGain {
            mode: ReplayGainMode::Track,
            preamp_db: f64::INFINITY,
        });
        assert!(matches!(
            events.recv_timeout(Duration::from_secs(2)),
            Some(Event::Error {
                request_id: Some(id),
                error: CoreError::InvalidConfig(_),
            }) if id == invalid_req
        ));

        let unauth_req = core.dispatch(Command::Connect);
        assert_eq!(
            events.recv_timeout(Duration::from_secs(2)),
            Some(Event::Error {
                request_id: Some(unauth_req),
                error: CoreError::AuthRequired,
            })
        );

        core.shutdown();
        let after_shutdown = core.dispatch(Command::Connect);
        assert_eq!(
            events.recv_timeout(Duration::from_secs(2)),
            Some(Event::Error {
                request_id: Some(after_shutdown),
                error: CoreError::Shutdown,
            })
        );
        Ok(())
    }

    #[test]
    fn core_handle_shutdown_does_not_panic_inside_tokio_runtime() -> Result<(), CoreError> {
        let outer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| CoreError::RuntimeInit(err.to_string()))?;
        outer.block_on(async {
            let core = Core::start_in_memory(
                test_config()?,
                PlatformAdapters::builder(Arc::new(InMemorySecretStore::default())).build(),
            )?;
            core.shutdown();
            drop(core);
            Ok::<(), CoreError>(())
        })?;
        Ok(())
    }

    #[test]
    fn snapshot_interpolates_remote_and_local_positions_and_respects_stopped() {
        let mut snapshot = AppSnapshot::default();
        snapshot.connect.clock_offset_ms = 500;
        snapshot.connect.session.playback = Playback::Playing {
            index: 0,
            position_ms: 10_000,
            anchored_at_ms: 2_000,
        };
        assert_eq!(snapshot.playback_position_ms(3_000), Some(11_500));

        snapshot.playback.is_active_player = true;
        snapshot.playback.local_position = Some(LocalPosition {
            position_ms: 12_000,
            anchored_at_ms: 2_500,
        });
        assert_eq!(snapshot.playback_position_ms(3_000), Some(12_500));

        snapshot.connect.session.playback = Playback::Paused {
            index: 0,
            position_ms: 12_000,
        };
        assert_eq!(snapshot.playback_position_ms(9_000), Some(12_000));

        snapshot.connect.session.playback = Playback::Stopped;
        assert_eq!(snapshot.playback_position_ms(9_000), None);
    }
}
