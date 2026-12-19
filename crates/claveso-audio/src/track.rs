use claveso_core::CoreError;
use claveso_core::protocol::Id;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSource;

use crate::decode::TrackDecoder;
use crate::output::{OutputConfig, step_gain};
use crate::resample::AudioConverter;
use crate::stream::{ProgressiveMediaSource, StreamCancelHandle};

pub(crate) struct PendingSource {
    pub(crate) track_id: Id,
    pub(crate) start_ms: u64,
    pub(crate) gain: f32,
    pub(crate) hint: Hint,
    pub(crate) media: ProgressiveMediaSource,
    pub(crate) cancel: StreamCancelHandle,
}

impl PendingSource {
    pub(crate) fn open_decoder(self) -> (Result<TrackDecoder, CoreError>, OpenedSource) {
        let seekable = self.media.is_seekable();
        let decoder = TrackDecoder::open_media_source(Box::new(self.media), &self.hint, seekable);
        let opened = OpenedSource {
            track_id: self.track_id,
            start_ms: self.start_ms,
            gain: self.gain,
            cancel: self.cancel,
        };
        (decoder, opened)
    }
}

pub(crate) struct OpenedSource {
    pub(crate) track_id: Id,
    pub(crate) start_ms: u64,
    pub(crate) gain: f32,
    pub(crate) cancel: StreamCancelHandle,
}

pub(crate) struct ActiveTrack {
    pub(crate) track_id: Id,
    pub(crate) decoder: TrackDecoder,
    pub(crate) converter: AudioConverter,
    pub(crate) cancel: StreamCancelHandle,
    pub(crate) gain: f32,
    applied_gain: f32,
    decoder_done: bool,
}

pub(crate) enum Decoded {
    Pcm,
    Eof,
}

impl ActiveTrack {
    pub(crate) fn new(decoder: TrackDecoder, source: OpenedSource, output: OutputConfig) -> Self {
        let spec = decoder.spec();
        Self {
            track_id: source.track_id,
            decoder,
            converter: AudioConverter::with_layout(
                spec.layout,
                spec.sample_rate,
                output.channels,
                output.sample_rate,
            ),
            cancel: source.cancel,
            gain: source.gain,
            applied_gain: source.gain,
            decoder_done: false,
        }
    }

    pub(crate) fn decode_into(
        &mut self,
        output: OutputConfig,
        pcm: &mut Vec<f32>,
    ) -> Result<Decoded, CoreError> {
        if self.decoder_done {
            return Ok(Decoded::Eof);
        }
        let Some(chunk) = self.decoder.next_packet()? else {
            self.decoder_done = true;
            pcm.clear();
            self.converter.finish(pcm);
            if pcm.is_empty() {
                return Ok(Decoded::Eof);
            }
            self.apply_gain(pcm);
            return Ok(Decoded::Pcm);
        };
        if !self
            .converter
            .matches_input(chunk.spec.layout, chunk.spec.sample_rate)
        {
            self.converter = AudioConverter::with_layout(
                chunk.spec.layout,
                chunk.spec.sample_rate,
                output.channels,
                output.sample_rate,
            );
        }
        pcm.clear();
        self.converter.process(chunk.samples, pcm);
        self.apply_gain(pcm);
        Ok(Decoded::Pcm)
    }

    fn apply_gain(&mut self, pcm: &mut [f32]) {
        for sample in pcm {
            self.applied_gain = step_gain(self.applied_gain, self.gain);
            *sample *= self.applied_gain;
        }
    }
}

pub(crate) fn safe_gain(gain: f32) -> f32 {
    if gain.is_finite() && gain >= 0.0 {
        gain
    } else {
        1.0
    }
}
