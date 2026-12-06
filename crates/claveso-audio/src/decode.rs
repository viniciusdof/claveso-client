use std::sync::OnceLock;

#[cfg(test)]
use claveso_core::AudioSource;
use claveso_core::CoreError;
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

#[cfg(test)]
use crate::stream::ProgressiveMediaSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DecodedSpec {
    pub(crate) sample_rate: u32,
    pub(crate) channels: usize,
}

pub(crate) struct TrackDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    spec: DecodedSpec,
    seekable: bool,
    pcm_scratch: Vec<f32>,
}

pub(crate) struct DecodedChunk<'a> {
    pub(crate) samples: &'a [f32],
    pub(crate) spec: DecodedSpec,
}

impl TrackDecoder {
    #[cfg(test)]
    pub(crate) fn open(source: AudioSource) -> Result<Self, CoreError> {
        let hint = hint_from_content_type(source.content_type.as_deref());
        let (media, _cancel) = ProgressiveMediaSource::spawn(source.reader, source.content_length);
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

        let sample_rate = codec_params.sample_rate.unwrap_or(48_000);
        let channels = codec_params
            .channels
            .as_ref()
            .map_or(2, symphonia::core::audio::Channels::count)
            .max(1);

        let decoder = codec_registry()
            .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
            .map_err(|err| CoreError::Audio(format!("decoder init failed: {err}")))?;

        Ok(Self {
            format,
            decoder,
            track_id,
            time_base,
            spec: DecodedSpec {
                sample_rate,
                channels,
            },
            seekable,
            pcm_scratch: Vec::with_capacity(8_192),
        })
    }

    #[must_use]
    pub(crate) const fn spec(&self) -> DecodedSpec {
        self.spec
    }

    pub(crate) fn seek(&mut self, position_ms: u64) -> Result<u64, CoreError> {
        if !self.seekable {
            return Err(CoreError::Audio(
                "stream does not support local seeking".to_owned(),
            ));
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

        if let Some(tb) = self.time_base
            && let Some(actual_time) = tb.calc_time(sought.actual_ts)
        {
            let (secs, nanos) = actual_time.parts();
            let actual_secs = u64::try_from(secs.max(0)).unwrap_or(0);
            let actual_ms = actual_secs
                .saturating_mul(1_000)
                .saturating_add(u64::from(nanos / 1_000_000));
            return Ok(actual_ms);
        }
        Ok(position_ms)
    }

    pub(crate) fn next_packet(&mut self) -> Result<Option<DecodedChunk<'_>>, CoreError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(None),
                Err(SymphoniaError::IoError(err))
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None);
                }
                Err(SymphoniaError::IoError(err))
                    if err.kind() == std::io::ErrorKind::Interrupted =>
                {
                    return Ok(None);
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
                    self.spec = DecodedSpec {
                        sample_rate: spec.rate(),
                        channels: spec.channels().count().max(1),
                    };
                    self.pcm_scratch.clear();
                    decoded.copy_to_vec_interleaved(&mut self.pcm_scratch);
                    return Ok(Some(DecodedChunk {
                        samples: &self.pcm_scratch,
                        spec: self.spec,
                    }));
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
