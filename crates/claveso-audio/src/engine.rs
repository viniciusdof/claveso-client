use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use claveso_core::protocol::Id;
use claveso_core::{AudioEvent, AudioEventSink, AudioSource, CoreError};
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSource;
use tracing::{debug, warn};

use crate::decode::{SeekOutcome, TrackDecoder, hint_from_content_type};
use crate::output::{ActiveOutput, GainAtomics, OutputConfig, OutputFactory, step_gain};
use crate::resample::AudioConverter;
use crate::stream::{ProgressiveMediaSource, StallHook, StreamCancelHandle, StreamConfig};

const IDLE_POLL: Duration = Duration::from_millis(5);
const POSITION_EMIT_INTERVAL: Duration = Duration::from_millis(200);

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
struct CancelRegistry {
    active: Option<StreamCancelHandle>,
    prefetched: Option<StreamCancelHandle>,
    adoption_candidate: Option<Id>,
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

pub(crate) struct EngineController {
    tx: Sender<EngineCommand>,
    sink: Arc<Mutex<Option<AudioEventSink>>>,
    gain: Arc<GainAtomics>,
    cancels: Arc<Mutex<CancelRegistry>>,
    command_gen: Arc<AtomicU64>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl EngineController {
    #[cfg(test)]
    pub(crate) fn spawn(output_factory: Arc<dyn OutputFactory>) -> Self {
        Self::spawn_with_config(output_factory, StreamConfig::default())
    }

    pub(crate) fn spawn_with_config(
        output_factory: Arc<dyn OutputFactory>,
        stream_config: StreamConfig,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let sink = Arc::new(Mutex::new(None));
        let gain = Arc::new(GainAtomics::default());
        let cancels = Arc::new(Mutex::new(CancelRegistry::default()));
        let command_gen = Arc::new(AtomicU64::new(0));

        let worker_sink = Arc::clone(&sink);
        let worker_gain = Arc::clone(&gain);
        let worker_cancels = Arc::clone(&cancels);
        let worker_gen = Arc::clone(&command_gen);
        let handle = thread::Builder::new()
            .name("claveso-audio-worker".to_owned())
            .spawn(move || {
                let mut worker = AudioWorker::new(
                    output_factory,
                    stream_config,
                    worker_sink,
                    worker_gain,
                    worker_cancels,
                    worker_gen,
                );
                worker.run(&rx);
            })
            .ok();

        Self {
            tx,
            sink,
            gain,
            cancels,
            command_gen,
            worker: Mutex::new(handle),
        }
    }

    pub(crate) fn set_event_sink(&self, sink: AudioEventSink) {
        if let Ok(mut guard) = self.sink.lock() {
            *guard = Some(sink);
        }
    }

    pub(crate) fn load(&self, source: AudioSource) -> Result<(), CoreError> {
        self.gain.set_user_paused(false);
        let generation = self.command_gen.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut reg) = self.cancels.lock() {
            reg.cancel_all();
        }
        self.send(EngineCommand::Load { source, generation })
    }

    pub(crate) fn stop(&self) -> Result<(), CoreError> {
        self.command_gen.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut reg) = self.cancels.lock() {
            reg.cancel_all();
        }
        self.send(EngineCommand::Stop)
    }

    pub(crate) fn set_paused(&self, paused: bool) -> Result<(), CoreError> {
        self.gain.set_user_paused(paused);
        self.send(if paused {
            EngineCommand::Pause
        } else {
            EngineCommand::Resume
        })
    }

    pub(crate) fn send(&self, cmd: EngineCommand) -> Result<(), CoreError> {
        self.tx
            .send(cmd)
            .map_err(|_| CoreError::Audio("audio worker thread stopped".to_owned()))
    }

    pub(crate) fn set_volume(&self, volume: u8) {
        self.gain.set_volume(volume);
    }

    pub(crate) fn adopt(&self, track_id: Id) -> bool {
        let adoptable = self.cancels.lock().is_ok_and(|mut reg| {
            reg.adoption_candidate
                .take_if(|candidate| *candidate == track_id)
                .is_some()
        });
        if adoptable {
            self.gain.set_user_paused(false);
        }
        adoptable && self.send(EngineCommand::Adopt(track_id)).is_ok()
    }

    pub(crate) fn set_gain_linear(&self, track_id: Id, gain: f32) -> Result<(), CoreError> {
        self.send(EngineCommand::SetGain(track_id, gain))
    }
}

impl Drop for EngineController {
    fn drop(&mut self) {
        self.command_gen.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut reg) = self.cancels.lock() {
            reg.cancel_all();
        }
        let _ = self.tx.send(EngineCommand::Shutdown);
        if let Ok(mut guard) = self.worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

struct ActiveTrack {
    track_id: Id,
    decoder: TrackDecoder,
    converter: AudioConverter,
    cancel: StreamCancelHandle,
    gain: f32,
    applied_gain: f32,
}

struct PrefetchedSource {
    track_id: Id,
    start_ms: u64,
    gain: f32,
    hint: Hint,
    seekable: bool,
    media: ProgressiveMediaSource,
    cancel: StreamCancelHandle,
}

struct TrackSegment {
    track_id: Id,
    start_sample: u64,
    end_sample: Option<u64>,
    start_ms: u64,
    promoted_from_prefetch: bool,
}

struct AudioWorker {
    output_factory: Arc<dyn OutputFactory>,
    stream_config: StreamConfig,
    sink: Arc<Mutex<Option<AudioEventSink>>>,
    gain: Arc<GainAtomics>,
    cancels: Arc<Mutex<CancelRegistry>>,
    command_gen: Arc<AtomicU64>,
    output_device: Option<String>,
    output: Option<ActiveOutput>,
    active: Option<ActiveTrack>,
    prefetched: Option<PrefetchedSource>,
    segments: VecDeque<TrackSegment>,
    pending_pcm: Vec<f32>,
    pending_offset: usize,
    paused: bool,
    priming: bool,
    buffering: bool,
    stall_reported: Arc<AtomicBool>,
    last_position_emit: Instant,
    last_position_ms: Option<(Id, u64)>,
}

impl AudioWorker {
    fn new(
        output_factory: Arc<dyn OutputFactory>,
        stream_config: StreamConfig,
        sink: Arc<Mutex<Option<AudioEventSink>>>,
        gain: Arc<GainAtomics>,
        cancels: Arc<Mutex<CancelRegistry>>,
        command_gen: Arc<AtomicU64>,
    ) -> Self {
        Self {
            output_factory,
            stream_config,
            sink,
            gain,
            cancels,
            command_gen,
            output_device: None,
            output: None,
            active: None,
            prefetched: None,
            segments: VecDeque::new(),
            pending_pcm: Vec::with_capacity(16_384),
            pending_offset: 0,
            paused: false,
            priming: false,
            buffering: false,
            stall_reported: Arc::new(AtomicBool::new(false)),
            last_position_emit: Instant::now(),
            last_position_ms: None,
        }
    }

    fn run(&mut self, rx: &Receiver<EngineCommand>) {
        loop {
            if self.active.is_none() && self.segments.is_empty() {
                match rx.recv() {
                    Ok(cmd) => {
                        if !self.handle_command(cmd) {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }

            while let Ok(cmd) = rx.try_recv() {
                if !self.handle_command(cmd) {
                    return;
                }
            }

            self.check_output_progress();

            if self.pending_offset < self.pending_pcm.len() {
                self.push_pending_pcm();
            }

            if self.pending_offset < self.pending_pcm.len() {
                if !self.wait_briefly(rx) {
                    return;
                }
                continue;
            }

            if self.active.is_some() {
                self.decode_next_chunk();
            } else if !self.segments.is_empty() && !self.wait_briefly(rx) {
                return;
            }
        }
    }

    fn wait_briefly(&mut self, rx: &Receiver<EngineCommand>) -> bool {
        match rx.recv_timeout(IDLE_POLL) {
            Ok(cmd) => self.handle_command(cmd),
            Err(RecvTimeoutError::Timeout) => true,
            Err(RecvTimeoutError::Disconnected) => false,
        }
    }

    fn handle_command(&mut self, cmd: EngineCommand) -> bool {
        match cmd {
            EngineCommand::Load { source, generation } => self.handle_load(source, generation),
            EngineCommand::Prefetch(source) => self.handle_prefetch(source),
            EngineCommand::Adopt(track_id) => self.handle_adopt(track_id),
            EngineCommand::SetGain(track_id, gain) => self.handle_set_gain(track_id, gain),
            EngineCommand::Pause => self.handle_pause(true),
            EngineCommand::Resume => self.handle_pause(false),
            EngineCommand::Seek(track_id, position_ms) => self.handle_seek(track_id, position_ms),
            EngineCommand::SetOutputDevice(device) => self.handle_set_output_device(device),
            EngineCommand::Stop => self.handle_stop(),
            EngineCommand::Shutdown => {
                self.handle_stop();
                return false;
            }
        }
        true
    }

    fn handle_set_gain(&mut self, track_id: Id, gain: f32) {
        let gain = safe_gain(gain);
        if let Some(active) = self.active.as_mut().filter(|a| a.track_id == track_id) {
            active.gain = gain;
        }
        if let Some(next) = self.prefetched.as_mut().filter(|p| p.track_id == track_id) {
            next.gain = gain;
        }
    }

    fn handle_adopt(&mut self, track_id: Id) {
        if let Some(front) = self.segments.front_mut()
            && front.promoted_from_prefetch
            && front.track_id == track_id
        {
            debug!(%track_id, "adopting seamlessly prefetched track");
            front.promoted_from_prefetch = false;
            self.update_adoption_candidate();
            self.handle_pause(false);
        }
    }

    fn handle_load(&mut self, source: AudioSource, generation: u64) {
        if generation != self.command_gen.load(Ordering::Acquire) {
            return;
        }

        let track_id = source.track_id;
        let start_ms = source.start_ms;
        let gain = safe_gain(source.gain_linear);
        self.clear_streams();

        let hint = hint_from_content_type(source.content_type.as_deref());
        let (media, cancel) = ProgressiveMediaSource::spawn_with_config(
            source.reader,
            source.content_length,
            self.stream_config,
        );
        let seekable = media.is_seekable();
        self.stall_reported.store(false, Ordering::Release);
        cancel.set_on_stall(self.stall_hook(track_id));

        if let Ok(mut reg) = self.cancels.lock() {
            reg.active = Some(cancel.clone());
        }
        // Check again after registering so a concurrent stop/load cancels this probe too.
        if generation != self.command_gen.load(Ordering::Acquire) {
            cancel.cancel();
            return;
        }

        let decoder = match TrackDecoder::open_media_source(Box::new(media), &hint, seekable) {
            Ok(decoder) => decoder,
            Err(err) => {
                if !cancel.is_cancelled() {
                    warn!(%track_id, error = %err, "failed to open audio stream");
                    self.emit(AudioEvent::Error {
                        track_id,
                        message: err.to_string(),
                    });
                }
                return;
            }
        };

        let spec = decoder.spec();
        if let Err(err) = self.ensure_output(OutputConfig {
            sample_rate: spec.sample_rate,
            channels: spec.channels,
        }) {
            warn!(%track_id, error = %err, "failed to open audio output");
            self.emit(AudioEvent::Error {
                track_id,
                message: err.to_string(),
            });
            return;
        }

        let Some(output) = &self.output else {
            return;
        };
        output.flush_queued();
        output.shared.set_paused(true);
        self.paused = false;
        self.priming = true;
        self.buffering = false;
        self.last_position_ms = None;

        let out_cfg = output.config;
        let start_sample = output.produced_samples;
        self.active = Some(ActiveTrack {
            track_id,
            decoder,
            converter: AudioConverter::new(
                spec.channels,
                spec.sample_rate,
                out_cfg.channels,
                out_cfg.sample_rate,
            ),
            cancel,
            gain,
            applied_gain: gain,
        });
        self.segments.clear();
        self.segments.push_back(TrackSegment {
            track_id,
            start_sample,
            end_sample: None,
            start_ms,
            promoted_from_prefetch: false,
        });
        self.update_adoption_candidate();
    }

    fn handle_prefetch(&mut self, source: AudioSource) {
        if let Some(old) = self.prefetched.take() {
            old.cancel.cancel();
        }
        let hint = hint_from_content_type(source.content_type.as_deref());
        let (media, cancel) = ProgressiveMediaSource::spawn_with_config(
            source.reader,
            source.content_length,
            self.stream_config,
        );
        let seekable = media.is_seekable();
        cancel.set_on_stall(self.stall_hook(source.track_id));
        if let Ok(mut reg) = self.cancels.lock() {
            reg.prefetched = Some(cancel.clone());
        }
        debug!(track_id = %source.track_id, "prefetched stream buffering started");
        self.prefetched = Some(PrefetchedSource {
            track_id: source.track_id,
            start_ms: source.start_ms,
            gain: safe_gain(source.gain_linear),
            hint,
            seekable,
            media,
            cancel,
        });
    }

    fn handle_pause(&mut self, paused: bool) {
        self.paused = paused;
        if let Some(output) = &self.output {
            output.shared.set_paused(paused || self.priming);
        }
        if paused && self.buffering {
            self.buffering = false;
            if let Some(seg) = self.segments.front() {
                self.emit(AudioEvent::Buffering {
                    track_id: seg.track_id,
                    buffering: false,
                });
            }
        }
    }

    fn handle_seek(&mut self, track_id: Id, position_ms: u64) {
        if self.segments.front().map(|s| s.track_id) != Some(track_id) {
            return;
        }
        let Some(active) = self.active.as_mut().filter(|a| a.track_id == track_id) else {
            self.emit(AudioEvent::ReloadRequired {
                track_id,
                position_ms,
            });
            return;
        };
        self.pending_pcm.clear();
        self.pending_offset = 0;
        if let Some(output) = &self.output {
            output.flush_queued();
            output.shared.set_paused(true);
            self.priming = true;
        }
        match active.decoder.seek(position_ms) {
            Ok(SeekOutcome::Sought(actual_ms)) => {
                active.converter.reset();
                if let Some(output) = &self.output {
                    let start_sample = output.produced_samples;
                    self.segments.clear();
                    self.segments.push_back(TrackSegment {
                        track_id,
                        start_sample,
                        end_sample: None,
                        start_ms: actual_ms,
                        promoted_from_prefetch: false,
                    });
                }
                self.update_adoption_candidate();
                self.last_position_ms = Some((track_id, actual_ms));
                self.last_position_emit = Instant::now();
                self.emit(AudioEvent::Position {
                    track_id,
                    position_ms: actual_ms,
                });
            }
            Ok(SeekOutcome::ReloadRequired) => {
                self.emit(AudioEvent::ReloadRequired {
                    track_id,
                    position_ms,
                });
            }
            Err(err) => {
                if !active.cancel.is_cancelled() {
                    warn!(%track_id, position_ms, error = %err, "local audio seek failed");
                    self.emit(AudioEvent::Error {
                        track_id,
                        message: err.to_string(),
                    });
                }
            }
        }
    }

    fn handle_set_output_device(&mut self, device: Option<String>) {
        if self.output_device == device {
            return;
        }
        self.output_device = device;
        let Some(output) = &self.output else {
            return;
        };
        let consumed = output.shared.consumed_samples();
        let config = output.config;
        let heard = self.segments.front().map(|seg| {
            let elapsed = consumed.saturating_sub(seg.start_sample);
            (
                seg.track_id,
                seg.start_ms.saturating_add(config.samples_to_ms(elapsed)),
            )
        });
        self.handle_stop();
        if let Some((track_id, position_ms)) = heard {
            debug!(%track_id, position_ms, "reloading on the new output device");
            self.emit(AudioEvent::ReloadRequired {
                track_id,
                position_ms,
            });
        }
    }

    fn handle_stop(&mut self) {
        self.clear_streams();
        self.output = None;
        self.paused = false;
        self.priming = false;
        self.buffering = false;
        self.stall_reported.store(false, Ordering::Release);
        self.last_position_ms = None;
    }

    fn clear_streams(&mut self) {
        if let Some(active) = self.active.take() {
            active.cancel.cancel();
        }
        if let Some(prefetched) = self.prefetched.take() {
            prefetched.cancel.cancel();
        }
        if let Ok(mut reg) = self.cancels.lock() {
            reg.cancel_all();
        }
        self.pending_pcm.clear();
        self.pending_offset = 0;
        self.segments.clear();
        self.priming = false;
        if let Some(output) = &self.output {
            output.flush_queued();
        }
    }

    fn ensure_output(&mut self, preferred: OutputConfig) -> Result<(), CoreError> {
        if self.output.is_some() {
            return Ok(());
        }
        let opened = self.output_factory.open(
            self.output_device.as_deref(),
            preferred,
            Arc::clone(&self.gain),
        )?;
        self.output = Some(opened);
        Ok(())
    }

    fn decode_next_chunk(&mut self) {
        let Some(out_cfg) = self.output.as_ref().map(|o| o.config) else {
            return;
        };
        let Some(active) = &mut self.active else {
            return;
        };
        let track_id = active.track_id;

        match active.decoder.next_packet() {
            Ok(Some(chunk)) => {
                if !active
                    .converter
                    .matches_input(chunk.spec.channels, chunk.spec.sample_rate)
                {
                    active.converter = AudioConverter::new(
                        chunk.spec.channels,
                        chunk.spec.sample_rate,
                        out_cfg.channels,
                        out_cfg.sample_rate,
                    );
                }
                self.pending_pcm.clear();
                self.pending_offset = 0;
                active
                    .converter
                    .process(chunk.samples, &mut self.pending_pcm);
                for sample in &mut self.pending_pcm {
                    active.applied_gain = step_gain(active.applied_gain, active.gain);
                    *sample *= active.applied_gain;
                }
                self.push_pending_pcm();
            }
            Ok(None) => {
                if active.cancel.is_cancelled() {
                    self.active = None;
                } else {
                    self.on_active_track_eof();
                }
            }
            Err(err) => {
                let cancelled = active.cancel.is_cancelled();
                self.active = None;
                if !cancelled {
                    warn!(%track_id, error = %err, "audio decode failed");
                    self.emit(AudioEvent::Error {
                        track_id,
                        message: err.to_string(),
                    });
                }
            }
        }
    }

    fn on_active_track_eof(&mut self) {
        let produced = self.output.as_ref().map_or(0, |o| o.produced_samples);
        if let Some(last) = self.segments.back_mut()
            && last.end_sample.is_none()
        {
            last.end_sample = Some(produced);
        }
        self.active = None;
        if self.priming {
            self.priming = false;
            if let Some(output) = &self.output
                && !self.paused
            {
                output.shared.set_paused(false);
            }
        }

        let Some(next) = self.prefetched.take() else {
            if let Ok(mut reg) = self.cancels.lock() {
                reg.active = None;
            }
            return;
        };
        let Some(out_cfg) = self.output.as_ref().map(|o| o.config) else {
            next.cancel.cancel();
            return;
        };

        let next_id = next.track_id;
        let next_start_ms = next.start_ms;
        if let Ok(mut reg) = self.cancels.lock() {
            reg.active = Some(next.cancel.clone());
            reg.prefetched = None;
        }
        match TrackDecoder::open_media_source(Box::new(next.media), &next.hint, next.seekable) {
            Ok(decoder) => {
                let spec = decoder.spec();
                debug!(track_id = %next_id, "promoted prefetched track gaplessly");
                self.active = Some(ActiveTrack {
                    track_id: next_id,
                    decoder,
                    converter: AudioConverter::new(
                        spec.channels,
                        spec.sample_rate,
                        out_cfg.channels,
                        out_cfg.sample_rate,
                    ),
                    cancel: next.cancel,
                    gain: next.gain,
                    applied_gain: next.gain,
                });
                self.segments.push_back(TrackSegment {
                    track_id: next_id,
                    start_sample: produced,
                    end_sample: None,
                    start_ms: next_start_ms,
                    promoted_from_prefetch: true,
                });
            }
            Err(err) => {
                if !next.cancel.is_cancelled() {
                    warn!(track_id = %next_id, error = %err, "failed to open prefetched track");
                }
                next.cancel.cancel();
            }
        }
    }

    fn push_pending_pcm(&mut self) {
        let Some(output) = &mut self.output else {
            return;
        };
        let mut total_written = 0;
        while self.pending_offset < self.pending_pcm.len() {
            let remaining = &self.pending_pcm[self.pending_offset..];
            let free = output.producer.slots();
            let count = remaining.len().min(free);
            if count == 0 {
                break;
            }
            let Ok(mut chunk) = output.producer.write_chunk(count) else {
                break;
            };
            let (first, second) = chunk.as_mut_slices();
            let first_len = first.len();
            first.copy_from_slice(&remaining[..first_len]);
            if !second.is_empty() {
                second.copy_from_slice(&remaining[first_len..first_len + second.len()]);
            }
            let written = first_len + second.len();
            chunk.commit_all();
            self.pending_offset += written;
            total_written += written;
            output.produced_samples = output.produced_samples.saturating_add(written as u64);
        }
        if total_written > 0 && self.priming {
            self.priming = false;
            if !self.paused {
                output.shared.set_paused(false);
            }
        }
        if self.pending_offset >= self.pending_pcm.len() {
            self.pending_pcm.clear();
            self.pending_offset = 0;
        }
    }

    fn check_output_progress(&mut self) {
        let Some(output) = &self.output else {
            return;
        };

        if output.shared.has_stream_error() {
            let track_id = self
                .segments
                .front()
                .map_or_else(|| Id::from(0), |s| s.track_id);
            self.handle_stop();
            self.emit(AudioEvent::Error {
                track_id,
                message: "audio output device disconnected or failed".to_owned(),
            });
            return;
        }

        let consumed = output.shared.consumed_samples();
        let config = output.config;
        let is_underrun = output.shared.is_underrun();

        let mut ended_tracks = Vec::new();
        while let Some(front) = self.segments.front() {
            if let Some(end_sample) = front.end_sample
                && consumed >= end_sample
            {
                ended_tracks.push(front.track_id);
                let _ = self.segments.pop_front();
            } else {
                break;
            }
        }
        if !ended_tracks.is_empty() {
            self.update_adoption_candidate();
        }
        for track_id in ended_tracks {
            self.emit(AudioEvent::TrackEnded { track_id });
        }

        if self.stall_reported.swap(false, Ordering::AcqRel) {
            self.buffering = true;
        }
        let now_buffering = !self.paused && !self.priming && self.active.is_some() && is_underrun;
        if now_buffering != self.buffering {
            self.buffering = now_buffering;
            if let Some(seg) = self.segments.front() {
                self.emit(AudioEvent::Buffering {
                    track_id: seg.track_id,
                    buffering: now_buffering,
                });
            }
        }

        if !self.paused
            && !self.priming
            && let Some(seg) = self.segments.front()
        {
            let elapsed_samples = consumed.saturating_sub(seg.start_sample);
            let position_ms = seg
                .start_ms
                .saturating_add(config.samples_to_ms(elapsed_samples));
            let changed_track = self
                .last_position_ms
                .is_none_or(|(prev_id, _)| prev_id != seg.track_id);
            let moved_enough = self
                .last_position_ms
                .is_none_or(|(_, prev_ms)| position_ms.abs_diff(prev_ms) >= 250);
            if changed_track
                || (moved_enough && self.last_position_emit.elapsed() >= POSITION_EMIT_INTERVAL)
            {
                self.last_position_ms = Some((seg.track_id, position_ms));
                self.last_position_emit = Instant::now();
                self.emit(AudioEvent::Position {
                    track_id: seg.track_id,
                    position_ms,
                });
            }
        }
    }

    fn update_adoption_candidate(&self) {
        let candidate = self
            .segments
            .front()
            .filter(|s| s.promoted_from_prefetch)
            .map(|s| s.track_id);
        if let Ok(mut reg) = self.cancels.lock() {
            reg.adoption_candidate = candidate;
        }
    }

    fn emit(&self, event: AudioEvent) {
        emit_to(&self.sink, event);
    }

    fn stall_hook(&self, track_id: Id) -> StallHook {
        let sink = Arc::clone(&self.sink);
        let gain = Arc::clone(&self.gain);
        let reported = Arc::clone(&self.stall_reported);
        Box::new(move || {
            if gain.user_paused() || reported.swap(true, Ordering::AcqRel) {
                return;
            }
            emit_to(
                &sink,
                AudioEvent::Buffering {
                    track_id,
                    buffering: true,
                },
            );
        })
    }
}

fn safe_gain(gain: f32) -> f32 {
    if gain.is_finite() && gain >= 0.0 {
        gain
    } else {
        1.0
    }
}

fn emit_to(sink: &Mutex<Option<AudioEventSink>>, event: AudioEvent) {
    if let Ok(guard) = sink.lock()
        && let Some(sink) = guard.as_ref()
    {
        sink(event);
    }
}
