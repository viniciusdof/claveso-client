//! Immutable reactive state snapshot exposed to frontends.

use std::collections::HashMap;
use std::sync::Arc;

use claveso_sdk::protocol::{
    ConnectDevice, CurrentUser, Id, Invitations, Lyrics, MemberRole, Playback, ServerInfo,
    SessionMember, SessionState, Track,
};

use crate::Command;
use crate::clock::now_unix_ms;
use crate::config::{AudioQuality, ProfileId, ReplayGainMode, ServerProfile};
use crate::i18n::Locale;
use crate::ports::OutputDevice;
use crate::theme::ThemeVariant;

/// Authentication lifecycle for the active profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AuthState {
    /// No active signed-in session.
    #[default]
    SignedOut,
    /// Sign-in or session restoration is in progress.
    SigningIn {
        /// Target profile identifier.
        profile_id: ProfileId,
    },
    /// Signed in as a registered device.
    SignedIn {
        /// Active profile identifier.
        profile_id: ProfileId,
        /// Signed-in user details.
        user: CurrentUser,
        /// Registered device identifier once issued or joined via Connect.
        device_id: Option<Id>,
        /// Advertised server metadata and capabilities.
        server_info: Box<ServerInfo>,
    },
}

/// Lifecycle state of the Connect WebSocket session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConnectStatus {
    /// Not connected.
    #[default]
    Disconnected,
    /// Initial handshake in progress.
    Connecting,
    /// Connected with live session updates.
    Connected,
    /// Connection lost; retrying in background.
    Reconnecting,
    /// Closed permanently (e.g. device revoked).
    Closed,
}

/// Authoritative Connect session mirror held by `claveso-core`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectSnapshot {
    /// Current WebSocket connection state.
    pub status: ConnectStatus,
    /// This client's Connect device identifier once joined.
    pub device_id: Option<Id>,
    /// Current playback session state.
    pub session: SessionState,
    /// Devices in the session and shared devices elsewhere.
    pub devices: Arc<Vec<ConnectDevice>>,
    /// Pending Jam invitations to and from the signed-in user.
    pub invitations: Invitations,
    /// Estimated server clock minus local clock in milliseconds.
    pub clock_offset_ms: i64,
}

/// Anchored playback position reported by the local [`crate::AudioBackend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalPosition {
    /// Track position in milliseconds at `anchored_at_ms`.
    pub position_ms: u64,
    /// Local wall-clock timestamp in Unix milliseconds.
    pub anchored_at_ms: i64,
}

/// Local audio playback status and user preferences.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackLocalState {
    /// Whether this client is currently rendering audio for the Connect session.
    pub is_active_player: bool,
    /// Whether the local audio pipeline is waiting for stream data.
    pub buffering: bool,
    /// Last anchored position reported by the local [`crate::AudioBackend`].
    pub local_position: Option<LocalPosition>,
    /// Preferred streaming quality / transcode profile.
    pub audio_quality: AudioQuality,
    /// Active `ReplayGain` 2.0 normalization mode.
    pub replay_gain_mode: ReplayGainMode,
    /// Active `ReplayGain` preamp offset in dB.
    pub preamp_db: f64,
    /// Most recent local playback error, if any.
    pub last_error: Option<String>,
    /// Chosen output device id; `None` follows the OS default device.
    pub output_device: Option<String>,
    /// Output devices from the last [`crate::Command::RefreshOutputDevices`].
    pub output_devices: Arc<Vec<OutputDevice>>,
}

impl Default for PlaybackLocalState {
    fn default() -> Self {
        Self {
            is_active_player: false,
            buffering: false,
            local_position: None,
            audio_quality: AudioQuality::default(),
            replay_gain_mode: ReplayGainMode::default(),
            preamp_db: 0.0,
            last_error: None,
            output_device: None,
            output_devices: Arc::new(Vec::new()),
        }
    }
}

/// Resolved metadata for the currently selected queue track.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    /// Track metadata when resolved.
    pub track: Option<Track>,
    /// Synced or plain lyrics when loaded.
    pub lyrics: Option<Lyrics>,
    /// Audio shape for the seek bar, once the server has analyzed the track.
    pub waveform: Option<claveso_sdk::protocol::Waveform>,
}

/// Disk used by cached covers and metadata.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheUsage {
    /// Bytes currently used.
    pub used_bytes: u64,
    /// Cover cache budget in bytes.
    pub max_bytes: u64,
}

/// User-facing preferences from `config.toml` that frontends apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiPreferences {
    /// Persisted theme variant.
    pub theme: ThemeVariant,
    /// Language the user picked; `None` follows the OS.
    pub locale_choice: Option<Locale>,
    /// OS language detected at startup.
    pub system_locale: Locale,
    /// Whether the seek bar draws the analyzed waveform.
    pub waveform: bool,
    /// Offset for one seek key press, in milliseconds.
    pub seek_step_ms: i64,
    /// Percentage points for one volume key press.
    pub volume_step: i8,
}

impl UiPreferences {
    /// Returns the language to render: the chosen one, else the OS language.
    #[must_use]
    pub fn locale(&self) -> Locale {
        self.locale_choice.unwrap_or(self.system_locale)
    }
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            theme: ThemeVariant::default(),
            locale_choice: None,
            system_locale: Locale::default(),
            waveform: true,
            seek_step_ms: 10_000,
            volume_step: 5,
        }
    }
}

/// Point-in-time immutable snapshot of `claveso-core` state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppSnapshot {
    /// Current authentication state.
    pub auth: AuthState,
    /// Configured server profiles.
    pub profiles: Arc<Vec<ServerProfile>>,
    /// Currently selected profile identifier.
    pub active_profile_id: Option<ProfileId>,
    /// Live Connect session state.
    pub connect: ConnectSnapshot,
    /// Resolved now-playing track and lyrics.
    pub now_playing: NowPlaying,
    /// Resolved metadata cache for tracks in the current queue.
    pub queue_tracks: Arc<HashMap<Id, Track>>,
    /// Local audio backend state and preferences.
    pub playback: PlaybackLocalState,
    /// Listen rule that applies to the signed-in user, once fetched.
    pub listen_rule: Option<claveso_sdk::protocol::UserListenRule>,
    /// Number of queued listening history entries waiting to flush.
    pub pending_history_count: usize,
    /// Presentation preferences persisted in `config.toml`.
    pub ui: UiPreferences,
    /// Cache usage from the last refresh, clear, or limit change.
    pub cache: CacheUsage,
}

impl AppSnapshot {
    /// Commands that play on `device` of this computer: choose it, then take over playback if
    /// another Connect device is active.
    #[must_use]
    pub fn play_here_commands(&self, device: Option<String>) -> Vec<Command> {
        let mut commands = vec![Command::SetOutputDevice { device }];
        if let Some(device_id) = self.connect.device_id
            && self.connect.session.active_device != Some(device_id)
        {
            commands.push(Command::TransferTo { device_id });
        }
        commands
    }

    /// Interpolates the current playback position at `local_now_ms` (Unix ms).
    #[must_use]
    pub fn playback_position_ms(&self, local_now_ms: i64) -> Option<u64> {
        let playback = self.connect.session.playback;
        if matches!(playback, Playback::Stopped) {
            return None;
        }
        if self.playback.is_active_player
            && let Some(local) = self.playback.local_position
        {
            return match playback {
                Playback::Playing { .. } => {
                    let elapsed = u64::try_from(local_now_ms.saturating_sub(local.anchored_at_ms))
                        .unwrap_or(0);
                    Some(local.position_ms.saturating_add(elapsed))
                }
                Playback::Paused { .. } | Playback::Buffering { .. } => Some(local.position_ms),
                Playback::Stopped => None,
            };
        }
        let server_now_ms = local_now_ms.saturating_add(self.connect.clock_offset_ms);
        playback.position_at(server_now_ms)
    }

    /// Interpolates the current playback position using the system wall clock.
    #[must_use]
    pub fn current_position_ms(&self) -> Option<u64> {
        self.playback_position_ms(now_unix_ms())
    }

    /// Session member entry for the signed-in user, when the session is known.
    #[must_use]
    pub fn current_member(&self) -> Option<&SessionMember> {
        let AuthState::SignedIn { user, .. } = &self.auth else {
            return None;
        };
        self.connect
            .session
            .members
            .iter()
            .find(|member| member.user_id == user.id)
    }

    /// Whether the signed-in user owns the current session.
    #[must_use]
    pub fn is_jam_host(&self) -> bool {
        self.current_member()
            .is_some_and(|member| member.role == MemberRole::Owner)
    }

    /// Whether the signed-in user joined another user's session.
    #[must_use]
    pub fn is_jam_guest(&self) -> bool {
        self.current_member()
            .is_some_and(|member| member.role != MemberRole::Owner)
    }
}
