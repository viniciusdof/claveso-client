use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use claveso_sdk::ConnectState;
use claveso_sdk::protocol::{Id, Playback, SessionCommand};
use tokio::sync::watch;

use crate::CoreError;
use crate::OutputDevice;
use crate::clock::Clock;
use crate::ports::{
    AudioBackend, AudioEvent, AudioEventSink, AudioSource, GatewayConnect, MediaCommand,
    MediaCommandSink, MediaControls, MediaMetadata, MediaPlaybackState,
};

pub(super) struct FakeConnect {
    pub(super) tx: watch::Sender<ConnectState>,
    pub(super) clock: Clock,
    pub(super) commands: Arc<Mutex<Vec<SessionCommand>>>,
}

fn apply_session_command(state: &mut ConnectState, command: SessionCommand, now_ms: i64) {
    state.session.seq += 1;
    let now = now_ms.saturating_add(state.clock_offset_ms);
    let index = state.session.playback.index();
    let position = state.session.playback.position_at(now).unwrap_or(0);
    match command {
        SessionCommand::PlayQueue {
            tracks,
            start_index,
        } => {
            state.session.queue = tracks;
            state.session.playback = Playback::Playing {
                index: start_index,
                position_ms: 0,
                anchored_at_ms: now,
            };
        }
        SessionCommand::TransferTo { device_id } => state.session.active_device = Some(device_id),
        SessionCommand::TrackEnded { index } => {
            state.session.playback = if index + 1 < state.session.queue.len() {
                Playback::Playing {
                    index: index + 1,
                    position_ms: 0,
                    anchored_at_ms: now,
                }
            } else {
                Playback::Stopped
            };
        }
        SessionCommand::Pause => {
            if let Some(index) = index {
                state.session.playback = Playback::Paused {
                    index,
                    position_ms: position,
                };
            }
        }
        SessionCommand::Resume => {
            if let Some(index) = index {
                state.session.playback = Playback::Playing {
                    index,
                    position_ms: position,
                    anchored_at_ms: now,
                };
            }
        }
        SessionCommand::Seek { position_ms } => {
            if let Some(index) = index {
                state.session.playback = Playback::Playing {
                    index,
                    position_ms,
                    anchored_at_ms: now,
                };
            }
        }
        SessionCommand::SetVolume { volume } => state.session.volume = volume.min(100),
        SessionCommand::SetShuffle { enabled } => {
            state.session.shuffle = enabled.then(|| (0..state.session.queue.len()).collect());
        }
        SessionCommand::SetRepeat { repeat } => state.session.repeat = repeat,
        SessionCommand::Enqueue { tracks } => state.session.queue.extend(tracks),
        _ => {}
    }
}

#[async_trait]
impl GatewayConnect for FakeConnect {
    fn state(&self) -> ConnectState {
        self.tx.borrow().clone()
    }

    fn subscribe(&self) -> watch::Receiver<ConnectState> {
        self.tx.subscribe()
    }

    async fn send(&self, command: SessionCommand) -> Result<(), CoreError> {
        if matches!(command, SessionCommand::PlayQueue { .. })
            && self.tx.borrow().session.active_device.is_none()
        {
            return Err(CoreError::Validation("no_active_device".to_owned()));
        }
        if let Ok(mut guard) = self.commands.lock() {
            guard.push(command.clone());
        }
        self.tx
            .send_modify(|state| apply_session_command(state, command, self.clock.now_ms()));
        Ok(())
    }
}

/// Audio backend that records loads, gain, and stops instead of producing sound.
#[derive(Default)]
pub struct FakeAudioBackend {
    sink: Mutex<Option<AudioEventSink>>,
    loaded: Mutex<Vec<Id>>,
    prefetched: Mutex<Vec<Id>>,
    source_gains: Mutex<Vec<(Id, f32)>>,
    adoptable: Mutex<Option<Id>>,
    adopted: Mutex<Vec<Id>>,
    gain_updates: Mutex<Vec<(Id, f32)>>,
    seeks: Mutex<Vec<(Id, u64)>>,
    stops: AtomicUsize,
    output_devices: Mutex<Vec<OutputDevice>>,
    selected_devices: Mutex<Vec<Option<String>>>,
}

impl FakeAudioBackend {
    /// Delivers `event` to the core as if the audio thread produced it; `TrackEnded` makes the last prefetch adoptable.
    pub fn emit(&self, event: AudioEvent) {
        if matches!(event, AudioEvent::TrackEnded { .. })
            && let Ok(mut adoptable) = self.adoptable.lock()
        {
            *adoptable = self.prefetched_tracks().last().copied();
        }
        if let Ok(guard) = self.sink.lock()
            && let Some(sink) = guard.as_ref()
        {
            sink(event);
        }
    }

    /// Track ids passed to `load`, in order.
    #[must_use]
    pub fn loaded_tracks(&self) -> Vec<Id> {
        self.loaded
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// Track ids passed to `prefetch`, in order.
    #[must_use]
    pub fn prefetched_tracks(&self) -> Vec<Id> {
        self.prefetched
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// `(track_id, gain_linear)` of every source passed to `load` or `prefetch`, in order.
    #[must_use]
    pub fn source_gains(&self) -> Vec<(Id, f32)> {
        self.source_gains
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// Track ids taken over through `adopt`, in order.
    #[must_use]
    pub fn adopted_tracks(&self) -> Vec<Id> {
        self.adopted
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// `(track_id, gain)` of every `set_gain_linear` call, in order.
    #[must_use]
    pub fn gain_updates(&self) -> Vec<(Id, f32)> {
        self.gain_updates
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// `(track_id, position_ms)` of every `seek` call, in order.
    #[must_use]
    pub fn seeks(&self) -> Vec<(Id, u64)> {
        self.seeks.lock().map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// Number of `stop` calls.
    #[must_use]
    pub fn stop_count(&self) -> usize {
        self.stops.load(Ordering::SeqCst)
    }

    /// Sets the devices `output_devices` returns.
    pub fn set_output_devices(&self, devices: Vec<OutputDevice>) {
        if let Ok(mut guard) = self.output_devices.lock() {
            *guard = devices;
        }
    }

    /// Every `set_output_device` argument, in order.
    #[must_use]
    pub fn selected_devices(&self) -> Vec<Option<String>> {
        self.selected_devices
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }
}

fn record<T>(slot: &Mutex<Vec<T>>, value: T) {
    if let Ok(mut guard) = slot.lock() {
        guard.push(value);
    }
}

impl AudioBackend for FakeAudioBackend {
    fn set_event_sink(&self, sink: AudioEventSink) {
        if let Ok(mut guard) = self.sink.lock() {
            *guard = Some(sink);
        }
    }

    fn load(&self, source: AudioSource) -> Result<(), CoreError> {
        record(&self.loaded, source.track_id);
        record(&self.source_gains, (source.track_id, source.gain_linear));
        Ok(())
    }

    fn adopt(&self, track_id: Id) -> bool {
        let adopted = self
            .adoptable
            .lock()
            .is_ok_and(|mut slot| slot.take_if(|id| *id == track_id).is_some());
        if adopted {
            record(&self.adopted, track_id);
        }
        adopted
    }

    fn prefetch(&self, source: AudioSource) -> Result<(), CoreError> {
        record(&self.prefetched, source.track_id);
        record(&self.source_gains, (source.track_id, source.gain_linear));
        Ok(())
    }

    fn pause(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn resume(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn seek(&self, track_id: Id, position_ms: u64) -> Result<(), CoreError> {
        record(&self.seeks, (track_id, position_ms));
        Ok(())
    }

    fn set_volume(&self, _volume: u8) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_gain_linear(&self, track_id: Id, gain: f32) -> Result<(), CoreError> {
        record(&self.gain_updates, (track_id, gain));
        Ok(())
    }

    fn stop(&self) -> Result<(), CoreError> {
        self.stops.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn output_devices(&self) -> Result<Vec<OutputDevice>, CoreError> {
        self.output_devices
            .lock()
            .map(|g| g.clone())
            .map_err(|_| CoreError::Audio("fake device list poisoned".to_owned()))
    }

    fn set_output_device(&self, device: Option<String>) -> Result<(), CoreError> {
        record(&self.selected_devices, device);
        Ok(())
    }
}

/// OS media controls stand-in that lets tests press media keys.
#[derive(Default)]
pub struct FakeMediaControls {
    sink: Mutex<Option<MediaCommandSink>>,
    updates: AtomicUsize,
}

impl FakeMediaControls {
    /// Number of `set_playback` calls.
    #[must_use]
    pub fn update_count(&self) -> usize {
        self.updates.load(Ordering::SeqCst)
    }

    /// Delivers `command` to the core as if the OS sent it.
    pub fn emit(&self, command: MediaCommand) {
        if let Ok(guard) = self.sink.lock()
            && let Some(sink) = guard.as_ref()
        {
            sink(command);
        }
    }
}

impl MediaControls for FakeMediaControls {
    fn set_command_sink(&self, sink: MediaCommandSink) {
        if let Ok(mut guard) = self.sink.lock() {
            *guard = Some(sink);
        }
    }

    fn set_metadata(&self, _metadata: Option<&MediaMetadata>) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_playback(&self, _state: MediaPlaybackState) -> Result<(), CoreError> {
        self.updates.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
