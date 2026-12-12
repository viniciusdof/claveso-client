use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use claveso_core::protocol::Id;
use claveso_core::{AudioEvent, AudioSource, CoreError};
use tracing::{debug, warn};

use super::AudioWorker;
use crate::decode::{SeekOutcome, hint_from_content_type};
use crate::output::OutputConfig;
use crate::segments::{self, TrackSegment};
use crate::stream::ProgressiveMediaSource;
use crate::track::{ActiveTrack, PendingSource, safe_gain};

impl AudioWorker {
    pub(super) fn handle_set_gain(&mut self, track_id: Id, gain: f32) {
        let gain = safe_gain(gain);
        if let Some(active) = self.active.as_mut().filter(|a| a.track_id == track_id) {
            active.gain = gain;
        }
        if let Some(next) = self.prefetched.as_mut().filter(|p| p.track_id == track_id) {
            next.gain = gain;
        }
    }

    pub(super) fn handle_adopt(&mut self, track_id: Id) {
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

    pub(super) fn spawn_source(&self, source: AudioSource) -> PendingSource {
        let hint = hint_from_content_type(source.content_type.as_deref());
        let (media, cancel) = ProgressiveMediaSource::spawn_with_config(
            source.reader,
            source.content_length,
            self.stream_config,
        );
        cancel.set_on_stall(self.stall_hook(source.track_id));
        PendingSource {
            track_id: source.track_id,
            start_ms: source.start_ms,
            gain: safe_gain(source.gain_linear),
            hint,
            media,
            cancel,
        }
    }

    pub(super) fn handle_load(&mut self, source: AudioSource, generation: u64) {
        if generation != self.controls.generation() {
            return;
        }
        self.clear_streams();
        self.stall_reported.store(false, Ordering::Release);
        let pending = self.spawn_source(source);
        let cancel = pending.cancel.clone();
        self.controls
            .with_cancels(|registry| registry.active = Some(cancel.clone()));
        // Check again after registering so a concurrent stop/load cancels this probe too.
        if generation != self.controls.generation() {
            cancel.cancel();
            return;
        }

        let (decoder, opened) = pending.open_decoder();
        let track_id = opened.track_id;
        let decoder = match decoder {
            Ok(decoder) => decoder,
            Err(err) => {
                if !opened.cancel.is_cancelled() {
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
        let out_cfg = output.config;
        let start_sample = output.produced_samples;
        self.paused = false;
        self.priming = true;
        self.buffering = false;
        self.reporter.reset();
        self.segments.clear();
        self.segments.push_back(TrackSegment::new(
            track_id,
            start_sample,
            opened.start_ms,
            false,
        ));
        self.active = Some(ActiveTrack::new(decoder, opened, out_cfg));
        self.update_adoption_candidate();
    }

    pub(super) fn handle_prefetch(&mut self, source: AudioSource) {
        if let Some(old) = self.prefetched.take() {
            old.cancel.cancel();
        }
        let pending = self.spawn_source(source);
        let cancel = pending.cancel.clone();
        self.controls
            .with_cancels(|registry| registry.prefetched = Some(cancel));
        debug!(track_id = %pending.track_id, "prefetched stream buffering started");
        self.prefetched = Some(pending);
    }

    pub(super) fn handle_pause(&mut self, paused: bool) {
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

    pub(super) fn handle_seek(&mut self, track_id: Id, position_ms: u64) {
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
                    self.segments.clear();
                    self.segments.push_back(TrackSegment::new(
                        track_id,
                        output.produced_samples,
                        actual_ms,
                        false,
                    ));
                }
                self.update_adoption_candidate();
                self.reporter.mark(track_id, actual_ms, Instant::now());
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

    pub(super) fn handle_set_output_device(&mut self, device: Option<String>) {
        if self.output_device == device {
            return;
        }
        self.output_device = device;
        let Some(output) = &self.output else {
            return;
        };
        let heard = segments::heard_position(
            &self.segments,
            output.shared.consumed_samples(),
            output.config,
        );
        self.handle_stop();
        if let Some((track_id, position_ms)) = heard {
            debug!(%track_id, position_ms, "reloading on the new output device");
            self.emit(AudioEvent::ReloadRequired {
                track_id,
                position_ms,
            });
        }
    }

    pub(super) fn handle_stop(&mut self) {
        self.clear_streams();
        self.output = None;
        self.paused = false;
        self.priming = false;
        self.buffering = false;
        self.stall_reported.store(false, Ordering::Release);
        self.reporter.reset();
    }

    pub(super) fn clear_streams(&mut self) {
        if let Some(active) = self.active.take() {
            active.cancel.cancel();
        }
        if let Some(prefetched) = self.prefetched.take() {
            prefetched.cancel.cancel();
        }
        self.controls.cancel_streams();
        self.pending_pcm.clear();
        self.pending_offset = 0;
        self.segments.clear();
        self.priming = false;
        if let Some(output) = &self.output {
            output.flush_queued();
        }
    }

    pub(super) fn ensure_output(&mut self, preferred: OutputConfig) -> Result<(), CoreError> {
        if self.output.is_some() {
            return Ok(());
        }
        let opened = self.output_factory.open(
            self.output_device.as_deref(),
            preferred,
            Arc::clone(&self.controls.gain),
        )?;
        self.output = Some(opened);
        Ok(())
    }
}
