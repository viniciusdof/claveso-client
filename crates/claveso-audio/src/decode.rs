use std::sync::OnceLock;

#[cfg(test)]
use claveso_core::AudioSource;
use claveso_core::CoreError;
use symphonia::core::audio::Channels;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};
use symphonia_opus::OpusDecoder;

use crate::resample::ChannelLayout;

#[cfg(test)]
use crate::stream::{ProgressiveMediaSource, StreamConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DecodedSpec {
    pub(crate) sample_rate: u32,
    pub(crate) channels: usize,
    pub(crate) layout: ChannelLayout,
}

impl DecodedSpec {
    fn new(sample_rate: Option<u32>, channels: Option<&Channels>) -> Result<Self, CoreError> {
        let sample_rate = sample_rate
            .filter(|rate| *rate > 0)
            .ok_or_else(|| CoreError::Audio("track missing sample rate".to_owned()))?;
        let channels =
            channels.ok_or_else(|| CoreError::Audio("track missing channel layout".to_owned()))?;
        let layout = ChannelLayout::from_channels(channels);
        if layout.count() == 0 {
            return Err(CoreError::Audio("track has no audio channels".to_owned()));
        }
        Ok(Self {
            sample_rate,
            channels: layout.count(),
            layout,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SeekOutcome {
    Sought(u64),
    ReloadRequired,
}

pub(crate) struct TrackDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    spec: DecodedSpec,
    seekable: bool,
    pcm_scratch: Vec<f32>,
    pcm_offset: usize,
    decoded_ns: u128,
}

pub(crate) struct DecodedChunk<'a> {
    pub(crate) samples: &'a [f32],
    pub(crate) spec: DecodedSpec,
}

impl TrackDecoder {
    #[cfg(test)]
    pub(crate) fn open(source: AudioSource) -> Result<Self, CoreError> {
        let hint = hint_from_content_type(source.content_type.as_deref());
        let (media, _cancel) = ProgressiveMediaSource::spawn_with_config(
            source.reader,
            source.content_length,
            StreamConfig::default(),
        );
        let seekable = media.is_seekable();
        Self::open_media_source(Box::new(media), &hint, seekable)
    }

    pub(crate) fn open_media_source(
        media: Box<dyn MediaSource>,
        hint: &Hint,
        seekable: bool,
    ) -> Result<Self, CoreError> {
        let mss = MediaSourceStream::new(media, MediaSourceStreamOptions::default());
        let format = symphonia::default::get_probe()
            .probe(
                hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|err| CoreError::Audio(format!("probe failed: {err}")))?;

        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| CoreError::Audio("no audio track found in stream".to_owned()))?;
        let track_id = track.id;
        let time_base = track.time_base;
        let codec_params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .ok_or_else(|| CoreError::Audio("track missing audio codec parameters".to_owned()))?
            .clone();

        let spec = DecodedSpec::new(codec_params.sample_rate, codec_params.channels.as_ref())?;

        let decoder = codec_registry()
            .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
            .map_err(|err| CoreError::Audio(format!("decoder init failed: {err}")))?;

        Ok(Self {
            format,
            decoder,
            track_id,
            time_base,
            spec,
            seekable,
            pcm_scratch: Vec::with_capacity(8_192),
            pcm_offset: 0,
            decoded_ns: 0,
        })
    }

    #[must_use]
    pub(crate) const fn spec(&self) -> DecodedSpec {
        self.spec
    }

    #[must_use]
    fn decoded_ms(&self) -> u64 {
        u64::try_from(self.decoded_ns / 1_000_000).unwrap_or(u64::MAX)
    }

    pub(crate) fn seek(&mut self, position_ms: u64) -> Result<SeekOutcome, CoreError> {
        if !self.seekable {
            if position_ms < self.decoded_ms() {
                return Ok(SeekOutcome::ReloadRequired);
            }
            self.seek_forward_by_discard(position_ms)?;
            return Ok(SeekOutcome::Sought(self.decoded_ms()));
        }
        let time = Time::from_millis_u64(position_ms);
        let sought = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|err| CoreError::Audio(format!("seek failed: {err}")))?;
        self.decoder.reset();
        self.pcm_scratch.clear();
        self.pcm_offset = 0;

        let actual_ms = if let Some(tb) = self.time_base
            && let Some(actual_time) = tb.calc_time(sought.actual_ts)
        {
            let (secs, nanos) = actual_time.parts();
            let actual_secs = u64::try_from(secs.max(0)).unwrap_or(0);
            actual_secs
                .saturating_mul(1_000)
                .saturating_add(u64::from(nanos / 1_000_000))
        } else {
            position_ms
        };
        self.decoded_ns = u128::from(actual_ms).saturating_mul(1_000_000);
        Ok(SeekOutcome::Sought(actual_ms))
    }

    fn seek_forward_by_discard(&mut self, position_ms: u64) -> Result<(), CoreError> {
        let target_ns = u128::from(position_ms).saturating_mul(1_000_000);
        while self.decoded_ns < target_ns {
            if self.pcm_offset >= self.pcm_scratch.len() && !self.decode_next_packet()? {
                break;
            }
            let channels = self.spec.channels.max(1);
            let avail_frames = (self.pcm_scratch.len() - self.pcm_offset) / channels;
            if avail_frames == 0 {
                self.pcm_offset = self.pcm_scratch.len();
                continue;
            }
            let avail_ns = frames_to_ns(avail_frames, self.spec.sample_rate);
            let remaining_ns = target_ns.saturating_sub(self.decoded_ns);
            if avail_ns <= remaining_ns {
                self.pcm_offset = self.pcm_scratch.len();
                self.decoded_ns = self.decoded_ns.saturating_add(avail_ns);
            } else {
                let skip_frames =
                    ns_to_frames(remaining_ns, self.spec.sample_rate).min(avail_frames);
                self.pcm_offset += skip_frames * channels;
                self.decoded_ns = self
                    .decoded_ns
                    .saturating_add(frames_to_ns(skip_frames, self.spec.sample_rate));
                break;
            }
        }
        Ok(())
    }

    fn decode_next_packet(&mut self) -> Result<bool, CoreError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(false),
                Err(SymphoniaError::IoError(err))
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(false);
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(err) => return Err(CoreError::Audio(format!("demux error: {err}"))),
            };

            if packet.track_id != self.track_id {
                continue;
            }

            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    if decoded.is_empty() {
                        continue;
                    }
                    let spec = decoded.spec();
                    self.spec = DecodedSpec::new(Some(spec.rate()), Some(spec.channels()))?;
                    self.pcm_scratch.clear();
                    self.pcm_offset = 0;
                    decoded.copy_to_vec_interleaved(&mut self.pcm_scratch);
                    return Ok(true);
                }
                Err(SymphoniaError::DecodeError(_)) => {
                    // Skip corrupt frames rather than aborting playback on transient packet errors.
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                }
                Err(err) => return Err(CoreError::Audio(format!("decode error: {err}"))),
            }
        }
    }

    pub(crate) fn next_packet(&mut self) -> Result<Option<DecodedChunk<'_>>, CoreError> {
        if self.pcm_offset >= self.pcm_scratch.len() && !self.decode_next_packet()? {
            return Ok(None);
        }
        let start = self.pcm_offset;
        self.pcm_offset = self.pcm_scratch.len();
        let samples = &self.pcm_scratch[start..];
        let frames = samples.len() / self.spec.channels.max(1);
        self.decoded_ns = self
            .decoded_ns
            .saturating_add(frames_to_ns(frames, self.spec.sample_rate));
        Ok(Some(DecodedChunk {
            samples,
            spec: self.spec,
        }))
    }
}

fn frames_to_ns(frames: usize, sample_rate: u32) -> u128 {
    let rate = u128::from(sample_rate.max(1));
    (frames as u128).saturating_mul(1_000_000_000) / rate
}

fn ns_to_frames(ns: u128, sample_rate: u32) -> usize {
    let rate = u128::from(sample_rate.max(1));
    usize::try_from(ns.saturating_mul(rate) / 1_000_000_000).unwrap_or(usize::MAX)
}

#[must_use]
pub(crate) fn codec_registry() -> &'static CodecRegistry {
    static REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        registry.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
        registry
    })
}

#[must_use]
pub(crate) fn hint_from_content_type(content_type: Option<&str>) -> Hint {
    let mut hint = Hint::new();
    let Some(raw) = content_type else {
        return hint;
    };
    let mime = raw
        .split(';')
        .next()
        .map_or_default(str::trim)
        .to_ascii_lowercase();
    if mime.is_empty() {
        return hint;
    }
    hint.mime_type(&mime);
    let ext = match mime.as_str() {
        "audio/flac" | "audio/x-flac" => Some("flac"),
        "audio/mpeg" | "audio/mp3" => Some("mp3"),
        "audio/ogg" | "application/ogg" | "audio/opus" => Some("ogg"),
        "audio/aac" | "audio/aacp" | "audio/x-aac" => Some("aac"),
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => Some("m4a"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some("wav"),
        "audio/aiff" | "audio/x-aiff" => Some("aiff"),
        "audio/webm" | "audio/x-matroska" => Some("webm"),
        _ => None,
    };
    if let Some(ext) = ext {
        hint.with_extension(ext);
    }
    hint
}

#[cfg(test)]
mod tests {
    use symphonia::core::audio::Position;

    use super::*;

    #[test]
    fn missing_or_invalid_audio_spec_is_rejected() {
        let stereo = Channels::Positioned(Position::FRONT_LEFT | Position::FRONT_RIGHT);
        assert!(DecodedSpec::new(Some(48_000), Some(&stereo)).is_ok());
        assert!(matches!(
            DecodedSpec::new(None, Some(&stereo)),
            Err(CoreError::Audio(_))
        ));
        assert!(matches!(
            DecodedSpec::new(Some(0), Some(&stereo)),
            Err(CoreError::Audio(_))
        ));
        assert!(matches!(
            DecodedSpec::new(Some(48_000), None),
            Err(CoreError::Audio(_))
        ));
        let no_channels = Channels::None;
        assert!(matches!(
            DecodedSpec::new(Some(48_000), Some(&no_channels)),
            Err(CoreError::Audio(_))
        ));
    }
}
