use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use claveso_core::AudioEvent;
use claveso_core::protocol::Id;
use tracing::warn;

use crate::controller::{Controls, EngineCommand, emit_to};
use crate::decode::DecodedSpec;
use crate::output::{ActiveOutput, OutputConfig, OutputFactory};
use crate::segments::{self, PositionReporter, TrackSegment};
use crate::stream::{StallHook, StreamCancelHandle, StreamConfig};

use self::decoder::{DecodeEvent, DecodeLink, DecodePoll};

const IDLE_POLL: Duration = Duration::from_millis(5);

pub(crate) mod commands;
pub(crate) mod decoder;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Worked,
    Idle,
    Stopped,
}

struct Opening {
    seek: Option<u64>,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag gates an independent playback state"
)]
pub(crate) struct AudioWorker {
    output_factory: Arc<dyn OutputFactory>,
    stream_config: StreamConfig,
    controls: Arc<Controls>,
    decode: DecodeLink,
    decode_epoch: u64,
    opening: Option<Opening>,
    output_device: Option<String>,
    output: Option<ActiveOutput>,
    active: Option<Id>,
    segments: VecDeque<TrackSegment>,
    pending_pcm: Vec<f32>,
    pending_offset: usize,
    paused: bool,
    priming: bool,
    buffering: bool,
    seeking: bool,
    stall_reported: Arc<AtomicBool>,
    reporter: PositionReporter,
    now: Instant,
}

impl AudioWorker {
    pub(crate) fn new(
        output_factory: Arc<dyn OutputFactory>,
        stream_config: StreamConfig,
        controls: Arc<Controls>,
        decode: DecodeLink,
        now: Instant,
    ) -> Self {
        Self {
            output_factory,
            stream_config,
            controls,
            decode,
            decode_epoch: 0,
            opening: None,
            output_device: None,
            output: None,
            active: None,
            segments: VecDeque::new(),
            pending_pcm: Vec::with_capacity(16_384),
            pending_offset: 0,
            paused: false,
            priming: false,
            buffering: false,
            seeking: false,
            stall_reported: Arc::new(AtomicBool::new(false)),
            reporter: PositionReporter::new(now),
            now,
        }
    }

    pub(crate) fn run(&mut self, rx: &Receiver<EngineCommand>) {
        loop {
            match self.step(rx, Instant::now()) {
                Step::Worked => {}
                Step::Idle => {
                    if !self.wait_for_command(rx) {
                        return;
                    }
                }
                Step::Stopped => return,
            }
        }
    }

    pub(crate) fn step(&mut self, rx: &Receiver<EngineCommand>, now: Instant) -> Step {
        self.now = now;
        let mut worked = false;
        while let Ok(command) = rx.try_recv() {
            if !self.handle_command(command) {
                return Step::Stopped;
            }
            worked = true;
        }
        if self.has_nothing_loaded() {
            return Step::Idle;
        }

        if self.pending_offset >= self.pending_pcm.len() {
            match self.decode.poll() {
                DecodePoll::Event(event) => {
                    self.handle_decode(event);
                    worked = true;
                }
                DecodePoll::Empty => {}
                DecodePoll::Gone => worked |= self.handle_decode_gone(),
            }
        }

        self.check_output_progress();

        if self.pending_offset < self.pending_pcm.len() {
            worked |= self.push_pending_pcm() > 0;
        }

        if worked { Step::Worked } else { Step::Idle }
    }

    fn has_nothing_loaded(&self) -> bool {
        self.active.is_none() && self.segments.is_empty()
    }

    fn wait_for_command(&mut self, rx: &Receiver<EngineCommand>) -> bool {
        if self.has_nothing_loaded() {
            return rx.recv().is_ok_and(|command| self.handle_command(command));
        }
        match rx.recv_timeout(IDLE_POLL) {
            Ok(command) => self.handle_command(command),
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

    fn handle_decode(&mut self, event: DecodeEvent) {
        if event.epoch() != self.decode_epoch {
            return;
        }
        match event {
            DecodeEvent::Opened {
                track_id,
                start_ms,
                spec,
                ..
            } => self.handle_opened(track_id, start_ms, spec),
            DecodeEvent::OpenFailed {
                track_id,
                cancelled,
                message,
                ..
            } => {
                self.opening = None;
                self.active = None;
                if !cancelled {
                    warn!(%track_id, error = %message, "failed to open audio stream");
                    self.emit(AudioEvent::Error { track_id, message });
                    self.controls
                        .with_cancels(|registry| registry.active = None);
                }
            }
            DecodeEvent::Pcm { samples, .. } => {
                if self.seeking {
                    self.decode.recycle(samples);
                } else if self.pending_pcm.is_empty() {
                    self.pending_pcm = samples;
                } else {
                    self.pending_pcm.extend_from_slice(&samples);
                }
            }
            DecodeEvent::Eof { .. } => self.on_active_track_eof(),
            DecodeEvent::TrackSwitched {
                track_id,
                start_ms,
                cancel,
                ..
            } => self.handle_track_switched(track_id, start_ms, cancel),
            DecodeEvent::Sought {
                track_id,
                actual_ms,
                ..
            } => self.handle_sought(track_id, actual_ms),
            DecodeEvent::ReloadRequired {
                track_id,
                position_ms,
                ..
            } => {
                self.seeking = false;
                self.emit(AudioEvent::ReloadRequired {
                    track_id,
                    position_ms,
                });
            }
            DecodeEvent::SeekFailed {
                track_id,
                cancelled,
                message,
                ..
            } => {
                self.seeking = false;
                if !cancelled {
                    warn!(%track_id, error = %message, "local audio seek failed");
                    self.emit(AudioEvent::Error { track_id, message });
                }
            }
            DecodeEvent::TrackError {
                track_id,
                cancelled,
                message,
                ..
            } => {
                self.active = None;
                self.opening = None;
                if !cancelled {
                    warn!(%track_id, error = %message, "audio decode failed");
                    self.emit(AudioEvent::Error { track_id, message });
                }
                self.clear_streams();
            }
        }
    }

    fn handle_opened(&mut self, track_id: Id, start_ms: u64, spec: DecodedSpec) {
        let Some(opening) = self.opening.take() else {
            return;
        };
        let preferred = OutputConfig {
            sample_rate: spec.sample_rate,
            channels: spec.channels,
        };
        if let Err(err) = self.ensure_output(preferred) {
            warn!(%track_id, error = %err, "failed to open audio output");
            self.emit(AudioEvent::Error {
                track_id,
                message: err.to_string(),
            });
            self.clear_streams();
            return;
        }
        let Some(output) = &self.output else {
            return;
        };
        let start_sample = output.produced_samples;
        let config = output.config;
        output.flush_queued();
        output.shared.set_paused(true);
        self.segments.clear();
        self.segments
            .push_back(TrackSegment::new(track_id, start_sample, start_ms, false));
        self.priming = true;
        self.buffering = false;
        self.reporter.reset();
        self.decode.start(self.decode_epoch, config);
        self.update_adoption_candidate();
        if let Some(position_ms) = opening.seek {
            self.start_seek(track_id, position_ms);
        }
    }

    fn handle_sought(&mut self, track_id: Id, actual_ms: u64) {
        self.seeking = false;
        self.pending_pcm.clear();
        self.pending_offset = 0;
        let Some(produced) = self.output.as_ref().map(|o| o.produced_samples) else {
            return;
        };
        self.segments.clear();
        self.segments
            .push_back(TrackSegment::new(track_id, produced, actual_ms, false));
        self.update_adoption_candidate();
        self.reporter.mark(track_id, actual_ms, self.now);
        self.emit(AudioEvent::Position {
            track_id,
            position_ms: actual_ms,
        });
    }

    fn start_seek(&mut self, track_id: Id, position_ms: u64) {
        self.pending_pcm.clear();
        self.pending_offset = 0;
        self.seeking = true;
        if let Some(output) = &self.output {
            output.flush_queued();
            output.shared.set_paused(true);
            self.priming = true;
        }
        self.decode.seek(self.decode_epoch, track_id, position_ms);
    }

    fn on_active_track_eof(&mut self) {
        let produced = self.output.as_ref().map_or(0, |o| o.produced_samples);
        segments::close_last(&mut self.segments, produced);
        self.active = None;
        self.opening = None;
        if self.priming {
            self.priming = false;
            if let Some(output) = &self.output
                && !self.paused
            {
                output.shared.set_paused(false);
            }
        }

        self.controls
            .with_cancels(|registry| registry.active = None);
    }

    fn handle_track_switched(&mut self, track_id: Id, start_ms: u64, cancel: StreamCancelHandle) {
        self.active = Some(track_id);
        let Some(produced) = self.output.as_ref().map(|o| o.produced_samples) else {
            return;
        };
        self.segments
            .push_back(TrackSegment::new(track_id, produced, start_ms, true));
        self.controls
            .with_cancels(|registry| registry.active = Some(cancel));
        self.update_adoption_candidate();
    }

    fn handle_decode_gone(&mut self) -> bool {
        let Some(track_id) = self
            .active
            .or_else(|| self.segments.front().map(|segment| segment.track_id))
        else {
            return false;
        };
        warn!(%track_id, "audio decoder thread stopped");
        self.emit(AudioEvent::Error {
            track_id,
            message: "audio decoder thread stopped".to_owned(),
        });
        self.clear_streams();
        true
    }

    fn push_pending_pcm(&mut self) -> usize {
        let Some(output) = &mut self.output else {
            return 0;
        };
        let written = output.push(&self.pending_pcm[self.pending_offset..]);
        self.pending_offset += written;
        if written > 0 && self.priming {
            self.priming = false;
            if !self.paused {
                output.shared.set_paused(false);
            }
        }
        if self.pending_offset >= self.pending_pcm.len() {
            let buffer = std::mem::take(&mut self.pending_pcm);
            self.pending_offset = 0;
            self.decode.recycle(buffer);
        }
        written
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

        let ended_tracks = segments::pop_ended(&mut self.segments, consumed);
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
            && let Some((track_id, position_ms)) =
                segments::heard_position(&self.segments, consumed, config)
            && self.reporter.due(track_id, position_ms, self.now)
        {
            self.emit(AudioEvent::Position {
                track_id,
                position_ms,
            });
        }
    }

    fn update_adoption_candidate(&self) {
        let candidate = segments::adoption_candidate(&self.segments);
        self.controls
            .with_cancels(|registry| registry.adoption_candidate = candidate);
    }

    fn emit(&self, event: AudioEvent) {
        self.controls.emit(event);
    }

    fn stall_hook(&self, track_id: Id) -> StallHook {
        let sink = Arc::clone(&self.controls.sink);
        let gain = Arc::clone(&self.controls.gain);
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

impl Drop for AudioWorker {
    fn drop(&mut self) {
        self.handle_stop();
    }
}
