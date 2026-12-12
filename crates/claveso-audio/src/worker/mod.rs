use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use claveso_core::AudioEvent;
use claveso_core::protocol::Id;
use tracing::{debug, warn};

use crate::controller::{Controls, EngineCommand, emit_to};

use crate::output::{ActiveOutput, OutputFactory};
use crate::segments::{self, PositionReporter, TrackSegment};
use crate::stream::{StallHook, StreamConfig};
use crate::track::{ActiveTrack, Decoded, PendingSource};

const IDLE_POLL: Duration = Duration::from_millis(5);

pub(crate) mod commands;

pub(crate) struct AudioWorker {
    output_factory: Arc<dyn OutputFactory>,
    stream_config: StreamConfig,
    controls: Arc<Controls>,
    output_device: Option<String>,
    output: Option<ActiveOutput>,
    active: Option<ActiveTrack>,
    prefetched: Option<PendingSource>,
    segments: VecDeque<TrackSegment>,
    pending_pcm: Vec<f32>,
    pending_offset: usize,
    paused: bool,
    priming: bool,
    buffering: bool,
    stall_reported: Arc<AtomicBool>,
    reporter: PositionReporter,
}

impl AudioWorker {
    pub(crate) fn new(
        output_factory: Arc<dyn OutputFactory>,
        stream_config: StreamConfig,
        controls: Arc<Controls>,
    ) -> Self {
        Self {
            output_factory,
            stream_config,
            controls,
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
            reporter: PositionReporter::new(Instant::now()),
        }
    }

    pub(crate) fn run(&mut self, rx: &Receiver<EngineCommand>) {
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

    fn decode_next_chunk(&mut self) {
        let Some(out_cfg) = self.output.as_ref().map(|o| o.config) else {
            return;
        };
        let Some(active) = &mut self.active else {
            return;
        };
        let track_id = active.track_id;

        match active.decode_into(out_cfg, &mut self.pending_pcm) {
            Ok(Decoded::Pcm) => {
                self.pending_offset = 0;
                self.push_pending_pcm();
            }
            Ok(Decoded::Eof) => {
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
                self.clear_streams();
            }
        }
    }

    fn on_active_track_eof(&mut self) {
        let produced = self.output.as_ref().map_or(0, |o| o.produced_samples);
        segments::close_last(&mut self.segments, produced);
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
            self.controls
                .with_cancels(|registry| registry.active = None);
            return;
        };
        let Some(out_cfg) = self.output.as_ref().map(|o| o.config) else {
            next.cancel.cancel();
            return;
        };

        let cancel = next.cancel.clone();
        self.controls.with_cancels(|registry| {
            registry.active = Some(cancel);
            registry.prefetched = None;
        });
        let (decoder, opened) = next.open_decoder();
        match decoder {
            Ok(decoder) => {
                debug!(track_id = %opened.track_id, "promoted prefetched track gaplessly");
                self.segments.push_back(TrackSegment::new(
                    opened.track_id,
                    produced,
                    opened.start_ms,
                    true,
                ));
                self.active = Some(ActiveTrack::new(decoder, opened, out_cfg));
            }
            Err(err) => {
                if !opened.cancel.is_cancelled() {
                    warn!(track_id = %opened.track_id, error = %err, "failed to open prefetched track");
                }
                opened.cancel.cancel();
            }
        }
    }

    fn push_pending_pcm(&mut self) {
        let Some(output) = &mut self.output else {
            return;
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
            && self.reporter.due(track_id, position_ms, Instant::now())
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
