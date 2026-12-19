use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use claveso_core::protocol::Id;
use claveso_core::{
    AudioBackend, AudioEvent, AudioEventSink, AudioSource, CoreError, OutputDevice,
};
use tracing::debug;

use crate::AudioEngine;
use crate::device::list_output_devices;
use crate::output::{GainAtomics, OutputFactory};
use crate::stream::{StreamCancelHandle, StreamConfig};
use crate::worker::AudioWorker;
use crate::worker::decoder::DecodeLink;

pub(crate) enum EngineCommand {
    Load {
        source: AudioSource,
        generation: u64,
    },
    Prefetch(AudioSource),
    Adopt(Id),
    SetGain(Id, f32),
    Pause,
    Resume,
    Seek(Id, u64),
    SetOutputDevice(Option<String>),
    Stop,
    Shutdown,
}

#[derive(Default)]
pub(crate) struct CancelRegistry {
    pub(crate) active: Option<StreamCancelHandle>,
    pub(crate) prefetched: Option<StreamCancelHandle>,
    pub(crate) adoption_candidate: Option<Id>,
}

impl CancelRegistry {
    fn cancel_all(&mut self) {
        if let Some(cancel) = self.active.take() {
            cancel.cancel();
        }
        if let Some(cancel) = self.prefetched.take() {
            cancel.cancel();
        }
        self.adoption_candidate = None;
    }
}

pub(crate) type SharedSink = Arc<Mutex<Option<AudioEventSink>>>;

#[derive(Default)]
pub(crate) struct Controls {
    pub(crate) sink: SharedSink,
    pub(crate) gain: Arc<GainAtomics>,
    cancels: Mutex<CancelRegistry>,
    generation: AtomicU64,
}

impl Controls {
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    fn invalidate(&self) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.cancel_streams();
        generation
    }

    pub(crate) fn cancel_streams(&self) {
        self.with_cancels(CancelRegistry::cancel_all);
    }

    pub(crate) fn with_cancels(&self, change: impl FnOnce(&mut CancelRegistry)) {
        if let Ok(mut registry) = self.cancels.lock() {
            change(&mut registry);
        }
    }

    fn take_adoption(&self, track_id: Id) -> bool {
        self.cancels.lock().is_ok_and(|mut registry| {
            registry
                .adoption_candidate
                .take_if(|candidate| *candidate == track_id)
                .is_some()
        })
    }

    pub(crate) fn emit(&self, event: AudioEvent) {
        emit_to(&self.sink, event);
    }
}

pub(crate) fn emit_to(sink: &Mutex<Option<AudioEventSink>>, event: AudioEvent) {
    if let Ok(guard) = sink.lock()
        && let Some(sink) = guard.as_ref()
    {
        sink(event);
    }
}

impl AudioEngine {
    pub(crate) fn spawn(
        output_factory: Arc<dyn OutputFactory>,
        stream_config: StreamConfig,
    ) -> Self {
        let (mut engine, rx) = Self::connect();
        let controls = Arc::clone(&engine.controls);
        engine.worker = thread::Builder::new()
            .name("claveso-audio-worker".to_owned())
            .spawn(move || {
                AudioWorker::new(
                    output_factory,
                    stream_config,
                    controls,
                    DecodeLink::spawn(),
                    Instant::now(),
                )
                .run(&rx);
            })
            .ok();
        engine
    }

    pub(crate) fn connect() -> (Self, Receiver<EngineCommand>) {
        let (tx, rx) = mpsc::channel();
        let engine = Self {
            tx,
            controls: Arc::new(Controls::default()),
            worker: None,
        };
        (engine, rx)
    }

    fn send(&self, cmd: EngineCommand) -> Result<(), CoreError> {
        self.tx
            .send(cmd)
            .map_err(|_| CoreError::Audio("audio worker thread stopped".to_owned()))
    }

    fn set_paused(&self, paused: bool) -> Result<(), CoreError> {
        self.controls.gain.set_user_paused(paused);
        self.send(if paused {
            EngineCommand::Pause
        } else {
            EngineCommand::Resume
        })
    }
}

impl AudioBackend for AudioEngine {
    fn set_event_sink(&self, sink: AudioEventSink) {
        if let Ok(mut guard) = self.controls.sink.lock() {
            *guard = Some(sink);
        }
    }

    fn load(&self, source: AudioSource) -> Result<(), CoreError> {
        debug!(track_id = %source.track_id, start_ms = source.start_ms, "audio load requested");
        self.controls.gain.set_user_paused(false);
        let generation = self.controls.invalidate();
        self.send(EngineCommand::Load { source, generation })
    }

    fn adopt(&self, track_id: Id) -> bool {
        let adoptable = self.controls.take_adoption(track_id);
        if adoptable {
            self.controls.gain.set_user_paused(false);
        }
        let adopted = adoptable && self.send(EngineCommand::Adopt(track_id)).is_ok();
        debug!(%track_id, adopted, "audio adopt requested");
        adopted
    }

    fn prefetch(&self, source: AudioSource) -> Result<(), CoreError> {
        debug!(track_id = %source.track_id, "audio prefetch requested");
        self.send(EngineCommand::Prefetch(source))
    }

    fn pause(&self) -> Result<(), CoreError> {
        debug!("audio pause requested");
        self.set_paused(true)
    }

    fn resume(&self) -> Result<(), CoreError> {
        debug!("audio resume requested");
        self.set_paused(false)
    }

    fn seek(&self, track_id: Id, position_ms: u64) -> Result<(), CoreError> {
        debug!(%track_id, position_ms, "audio seek requested");
        self.send(EngineCommand::Seek(track_id, position_ms))
    }

    fn set_volume(&self, volume: u8) -> Result<(), CoreError> {
        debug!(volume, "audio volume updated");
        self.controls.gain.set_volume(volume);
        Ok(())
    }

    fn set_gain_linear(&self, track_id: Id, gain: f32) -> Result<(), CoreError> {
        debug!(%track_id, gain, "audio ReplayGain multiplier updated");
        self.send(EngineCommand::SetGain(track_id, gain))
    }

    fn stop(&self) -> Result<(), CoreError> {
        debug!("audio stop requested");
        self.controls.invalidate();
        self.send(EngineCommand::Stop)
    }

    fn output_devices(&self) -> Result<Vec<OutputDevice>, CoreError> {
        list_output_devices()
    }

    fn set_output_device(&self, device: Option<String>) -> Result<(), CoreError> {
        debug!(?device, "audio output device selected");
        self.send(EngineCommand::SetOutputDevice(device))
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.controls.invalidate();
        let _ = self.tx.send(EngineCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
