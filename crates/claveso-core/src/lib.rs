//! UI-agnostic domain core for Claveso clients.

mod actor;
pub mod command;
pub mod config;
pub mod error;
pub mod event;
pub mod format;
pub mod gateway;
pub mod handle;
pub mod history;
pub mod playback;
pub mod ports;
pub mod snapshot;
pub mod storage;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod theme;

pub use claveso_sdk::protocol;
pub use claveso_sdk::{ConnectState, ConnectStatus as SdkConnectStatus};
pub use command::{Command, RequestId, SecretString};
pub use config::{
    AudioQuality, ClientFlavor, CoreConfig, CoreConfigBuilder, ProfileId, ReplayGainMode,
    ServerProfile,
};
pub use error::CoreError;
pub use event::Event;
pub use gateway::{GatewayFactory, SdkGateway, SdkGatewayFactory, map_sdk_error};
pub use handle::{Core, CoreHandle, EventSubscription};
pub use history::{DEFAULT_LISTEN_RULE, ListenTracker, is_listen, retry_backoff_ms};
pub use playback::{
    ActivePlayback, PlaybackAction, StreamPlan, compute_replay_gain_linear, next_prefetch_track,
    reconcile_connect, resolve_stream_plan, should_report_drift,
};
pub use ports::{
    AudioBackend, AudioEvent, AudioEventSink, AudioSource, AudioStreamReader, CoverPayload,
    GatewayConnect, InMemorySecretStore, MediaCommand, MediaCommandSink, MediaControls,
    MediaMetadata, MediaPlaybackState, NoopAudioBackend, NoopMediaControls, PlatformAdapters,
    PlatformAdaptersBuilder, SecretKey, SecretStore, ServerGateway, WakeupCallback,
};
pub use snapshot::{
    AppSnapshot, AuthState, ConnectSnapshot, ConnectStatus, LocalPosition, NowPlaying,
    PlaybackLocalState,
};
pub use storage::{LocalStore, PendingHistoryRow};

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use claveso_sdk::protocol::Playback;
    use uuid::Uuid;

    use super::*;

    fn test_config() -> Result<CoreConfig, CoreError> {
        let root = std::env::temp_dir().join(format!("claveso-core-unit-{}", Uuid::new_v4()));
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
            Err(CoreError::Validation(_))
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
    fn core_handle_dispatches_updates_and_wakes_ui() -> Result<(), CoreError> {
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_clone = Arc::clone(&wakes);
        let adapters = PlatformAdapters::builder()
            .on_wake(Arc::new(move || {
                wakes_clone.fetch_add(1, Ordering::SeqCst);
            }))
            .build();

        let core = Core::start_in_memory(test_config()?, adapters)?;
        let events = core.subscribe();

        let _ = core.dispatch(Command::SetAudioQuality {
            quality: AudioQuality::Transcode {
                profile: "opus-128".to_owned(),
            },
        });

        let event = events.recv_timeout(Duration::from_secs(2));
        assert_eq!(event, Some(Event::StateChanged));
        assert_eq!(
            core.snapshot().playback.audio_quality,
            AudioQuality::Transcode {
                profile: "opus-128".to_owned()
            }
        );
        assert!(wakes.load(Ordering::SeqCst) >= 1);

        core.shutdown();
        Ok(())
    }

    #[test]
    fn core_handle_reports_validation_auth_and_shutdown_errors() -> Result<(), CoreError> {
        let core = Core::start_in_memory(test_config()?, PlatformAdapters::default())?;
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
            let core = Core::start_in_memory(test_config()?, PlatformAdapters::default())?;
            core.shutdown();
            drop(core);
            Ok::<(), CoreError>(())
        })?;
        Ok(())
    }

    #[test]
    fn event_subscription_bounds_buffer_when_undrained() -> Result<(), CoreError> {
        let core = Core::start_in_memory(test_config()?, PlatformAdapters::default())?;
        let events = core.subscribe();

        for _ in 0..300 {
            let _ = core.dispatch(Command::SetAudioQuality {
                quality: AudioQuality::Original,
            });
        }
        core.shutdown();

        let mut received = 0usize;
        while events.try_recv().is_some() {
            received += 1;
        }
        assert!(received <= 256);
        assert!(received > 0);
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
