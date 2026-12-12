use std::sync::Arc;
use std::sync::atomic::Ordering;

use claveso_core::protocol::Id;
use claveso_core::{AudioEvent, AudioSource, CoreError};
use tracing::debug;

use super::AudioWorker;
use super::Opening;
use crate::decode::hint_from_content_type;
use crate::output::OutputConfig;
use crate::segments;
use crate::stream::ProgressiveMediaSource;
use crate::track::{PendingSource, safe_gain};

impl AudioWorker {
    pub(super) fn handle_set_gain(&mut self, track_id: Id, gain: f32) {
        self.decode
            .set_gain(self.decode_epoch, track_id, safe_gain(gain));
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
        let track_id = pending.track_id;
        self.controls
            .with_cancels(|registry| registry.active = Some(cancel.clone()));
        // Check again after registering so a concurrent stop/load cancels this probe too.
        if generation != self.controls.generation() {
            cancel.cancel();
            return;
        }

        if let Some(output) = &self.output {
            output.flush_queued();
            output.shared.set_paused(true);
        }
        self.segments.clear();
        self.paused = false;
        self.priming = true;
        self.buffering = false;
        self.seeking = false;
        self.reporter.reset();
        self.active = Some(track_id);
        self.opening = Some(Opening { seek: None });
        self.update_adoption_candidate();
        self.decode.load(pending, self.decode_epoch);
    }

    pub(super) fn handle_prefetch(&mut self, source: AudioSource) {
        let pending = self.spawn_source(source);
        let cancel = pending.cancel.clone();
        self.controls
            .with_cancels(|registry| registry.prefetched = Some(cancel));
        debug!(track_id = %pending.track_id, "prefetched stream buffering started");
        self.decode.prepare(pending, self.decode_epoch);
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
        if let Some(opening) = self.opening.as_mut() {
            if self.active == Some(track_id) {
                opening.seek = Some(position_ms);
            }
            return;
        }
        if self.segments.front().map(|segment| segment.track_id) != Some(track_id) {
            return;
        }
        if self.active != Some(track_id) {
            self.emit(AudioEvent::ReloadRequired {
                track_id,
                position_ms,
            });
            return;
        }
        self.start_seek(track_id, position_ms);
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
        self.controls.cancel_streams();
        self.decode.stop();
        self.decode_epoch += 1;
        self.active = None;
        self.opening = None;
        self.seeking = false;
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
