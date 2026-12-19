use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bytes::Bytes;
use claveso_core::protocol::Id;
use claveso_core::{AudioBackend, AudioEvent, AudioSource, AudioStreamReader, CoreError};

use crate::AudioEngine;
use crate::decode::{SeekOutcome, TrackDecoder};
use crate::output::test_support::CaptureOutputFactory;
use crate::output::{DEFAULT_BUFFER_MS, OutputFactory};
use crate::stream::StreamConfig;

struct ChunkedReader {
    chunks: VecDeque<Bytes>,
    dropped: Option<Arc<AtomicBool>>,
}

impl ChunkedReader {
    fn from_bytes(bytes: &[u8], chunk_size: usize) -> Box<dyn AudioStreamReader> {
        let chunks = bytes
            .chunks(chunk_size.max(1))
            .map(Bytes::copy_from_slice)
            .collect();
        Box::new(Self {
            chunks,
            dropped: None,
        })
    }
}

impl Drop for ChunkedReader {
    fn drop(&mut self) {
        if let Some(flag) = &self.dropped {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

impl AudioStreamReader for ChunkedReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        Ok(self.chunks.pop_front())
    }
}

struct FailingReader {
    chunks: VecDeque<Bytes>,
    failed: bool,
}

impl AudioStreamReader for FailingReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        if let Some(chunk) = self.chunks.pop_front() {
            return Ok(Some(chunk));
        }
        if !self.failed {
            self.failed = true;
            return Err(CoreError::Audio("simulated stream failure".to_owned()));
        }
        Ok(None)
    }
}

fn build_wav_pcm16(sample_rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let data_bytes = u32::try_from(samples.len() * 2).unwrap_or(0);
    let riff_size = 36_u32.saturating_add(data_bytes);
    let byte_rate = sample_rate
        .saturating_mul(u32::from(channels))
        .saturating_mul(2);
    let block_align = channels.saturating_mul(2);

    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn build_flac_constant_mono_48k(sample: i16) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(b"fLaC");
    out.extend_from_slice(&[0x80, 0x00, 0x00, 0x22]);
    out.extend_from_slice(&1024_u16.to_be_bytes());
    out.extend_from_slice(&1024_u16.to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let packed: u64 = (48_000_u64 << 44) | (15_u64 << 36) | 1024_u64;
    out.extend_from_slice(&packed.to_be_bytes());
    out.extend_from_slice(&[0_u8; 16]);

    let frame_start = out.len();
    let frame_header = [0xFF_u8, 0xF8, 0xAA, 0x08, 0x00];
    out.extend_from_slice(&frame_header);
    out.push(flac_crc8(&frame_header));
    out.push(0x00);
    out.extend_from_slice(&sample.to_be_bytes());
    let crc16 = flac_crc16(&out[frame_start..]);
    out.extend_from_slice(&crc16.to_be_bytes());
    out
}

fn flac_crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0_u8;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            if (crc & 0x80) != 0 {
                crc = (crc << 1) ^ 0x07;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn flac_crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0_u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x8005;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn build_ogg_opus_fixture() -> Vec<u8> {
    let opus_head: [u8; 19] = [
        b'O', b'p', b'u', b's', b'H', b'e', b'a', b'd', 1, 2, 0x38, 0x01, 0x80, 0xBB, 0x00, 0x00,
        0x00, 0x00, 0,
    ];
    let mut opus_tags = Vec::from(&b"OpusTags"[..]);
    opus_tags.extend_from_slice(&0_u32.to_le_bytes());
    opus_tags.extend_from_slice(&0_u32.to_le_bytes());

    let packet = [0xFC_u8, 0xFF, 0xFE];
    let mut ogg = Vec::new();
    push_ogg_page(&mut ogg, 0x02, 0, 1, 0, &[&opus_head]);
    push_ogg_page(&mut ogg, 0x00, 0, 1, 1, &[&opus_tags]);
    push_ogg_page(&mut ogg, 0x04, 2_880, 1, 2, &[&packet, &packet, &packet]);
    ogg
}

fn push_ogg_page(
    out: &mut Vec<u8>,
    header_type: u8,
    granule_pos: u64,
    serial: u32,
    seq: u32,
    packets: &[&[u8]],
) {
    let start = out.len();
    out.extend_from_slice(b"OggS");
    out.push(0);
    out.push(header_type);
    out.extend_from_slice(&granule_pos.to_le_bytes());
    out.extend_from_slice(&serial.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    let crc_offset = out.len();
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.push(u8::try_from(packets.len()).unwrap_or(0));
    for pkt in packets {
        out.push(u8::try_from(pkt.len()).unwrap_or(0));
    }
    for pkt in packets {
        out.extend_from_slice(pkt);
    }
    let crc = ogg_crc32(&out[start..]);
    out[crc_offset..crc_offset + 4].copy_from_slice(&crc.to_le_bytes());
}

fn ogg_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0_u32;
    for &byte in bytes {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            if (crc & 0x8000_0000) != 0 {
                crc = (crc << 1) ^ 0x04C1_1DB7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn make_source(
    track_id: i64,
    content_type: &str,
    bytes: &[u8],
    seekable: bool,
    start_ms: u64,
) -> AudioSource {
    AudioSource {
        track_id: Id::from(track_id),
        content_type: Some(content_type.to_owned()),
        content_length: seekable.then_some(bytes.len() as u64),
        start_ms,
        gain_linear: 1.0,
        reader: ChunkedReader::from_bytes(bytes, 1_024),
    }
}

const OUTLASTS_BUFFER: usize = 2 * 48 * 2 * DEFAULT_BUFFER_MS as usize;

fn pump_until(
    factory: &CaptureOutputFactory,
    events: &Arc<Mutex<Vec<AudioEvent>>>,
    timeout: Duration,
    predicate: impl FnMut(&[AudioEvent]) -> bool,
) -> bool {
    pump_with(
        factory,
        events,
        timeout,
        1_024,
        Duration::from_millis(2),
        predicate,
    )
}

fn pump_at_playback_speed(
    factory: &CaptureOutputFactory,
    events: &Arc<Mutex<Vec<AudioEvent>>>,
    timeout: Duration,
    predicate: impl FnMut(&[AudioEvent]) -> bool,
) -> bool {
    pump_with(
        factory,
        events,
        timeout,
        960,
        Duration::from_millis(10),
        predicate,
    )
}

fn pump_with(
    factory: &CaptureOutputFactory,
    events: &Arc<Mutex<Vec<AudioEvent>>>,
    timeout: Duration,
    samples: usize,
    pause: Duration,
    mut predicate: impl FnMut(&[AudioEvent]) -> bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let _ = factory.pump_samples(samples);
        if events.lock().is_ok_and(|g| predicate(&g)) {
            return true;
        }
        thread::sleep(pause);
    }
    false
}

#[test]
fn audio_engine_constructs_and_stops_cleanly() -> Result<(), CoreError> {
    let engine = AudioEngine::new();
    engine.set_volume(80)?;
    engine.set_gain_linear(Id::from(1), 1.0)?;
    engine.stop()?;
    Ok(())
}

fn build_adts_aac_fixture() -> Vec<u8> {
    let frame: [u8; 13] = [
        0xFF, 0xF1, 0x4C, 0x80, 0x01, 0xBF, 0xFC, 0x21, 0x10, 0x04, 0x60, 0x8C, 0x1C,
    ];
    let mut out = Vec::with_capacity(frame.len() * 3);
    for _ in 0..3 {
        out.extend_from_slice(&frame);
    }
    out
}

#[test]
fn adts_aac_live_transcode_decodes_end_to_end() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let aac = build_adts_aac_fixture();
    engine.load(make_source(3, "audio/aac", &aac, false, 15_000))?;

    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.contains(&AudioEvent::TrackEnded {
                track_id: Id::from(3),
            })
        }
    ));

    let recorded = events.lock().map_or_default(|g| g.clone());
    assert!(
        !recorded
            .iter()
            .any(|ev| matches!(ev, AudioEvent::Error { .. })),
        "unexpected audio errors: {recorded:?}"
    );
    engine.stop()?;
    Ok(())
}

#[test]
fn flac_fixture_decodes_cleanly() -> Result<(), CoreError> {
    let flac = build_flac_constant_mono_48k(16_384);
    let source = make_source(10, "audio/flac", &flac, true, 0);
    let mut decoder = TrackDecoder::open(source)?;
    let mut decoded_samples = Vec::new();
    while let Some(chunk) = decoder.next_packet()? {
        assert_eq!(chunk.spec.sample_rate, 48_000);
        assert_eq!(chunk.spec.channels, 1);
        decoded_samples.extend_from_slice(chunk.samples);
    }
    assert_eq!(decoded_samples.len(), 1_024);
    for sample in decoded_samples {
        assert!((sample - 0.5).abs() < 1e-3, "unexpected sample: {sample}");
    }
    Ok(())
}

#[test]
fn wav_fixture_decodes_resamples_and_applies_replay_gain() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    engine.set_volume(100)?;

    let wav = build_wav_pcm16(44_100, 2, &vec![16_384_i16; 4_410 * 2]);
    engine.load(AudioSource {
        gain_linear: 0.5,
        ..make_source(1, "audio/wav", &wav, true, 0)
    })?;

    assert!(pump_at_playback_speed(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.contains(&AudioEvent::TrackEnded {
                track_id: Id::from(1),
            })
        }
    ));

    let rendered = factory.total_rendered();
    let non_zero: Vec<f32> = rendered.into_iter().filter(|s| s.abs() > 1e-4).collect();
    assert!(
        non_zero.len() >= 9_000,
        "expected ~9600 resampled samples, got {}",
        non_zero.len()
    );
    let steady = &non_zero[2_000..non_zero.len() - 500];
    for &sample in steady {
        assert!(
            (sample - 0.25).abs() < 0.02,
            "expected ReplayGain-scaled 0.25, got {sample}"
        );
    }
    let recorded = events.lock().map_or_default(|g| g.clone());
    assert!(
        !recorded.iter().any(|ev| matches!(
            ev,
            AudioEvent::Buffering {
                buffering: true,
                ..
            }
        )),
        "normal load should not emit spurious buffering: {recorded:?}"
    );
    engine.stop()?;
    Ok(())
}

#[test]
fn ogg_opus_live_transcode_decodes_end_to_end() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let ogg_opus = build_ogg_opus_fixture();
    engine.load(make_source(
        2,
        "audio/ogg; codecs=opus",
        &ogg_opus,
        false,
        30_000,
    ))?;

    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.contains(&AudioEvent::TrackEnded {
                track_id: Id::from(2),
            })
        }
    ));

    let recorded = events.lock().map_or_default(|g| g.clone());
    assert!(
        recorded.iter().any(|ev| matches!(
            ev,
            AudioEvent::Position {
                track_id,
                position_ms
            } if *track_id == Id::from(2) && *position_ms >= 30_000
        )),
        "expected position anchored at start_ms=30_000, events={recorded:?}"
    );
    assert!(
        !recorded
            .iter()
            .any(|ev| matches!(ev, AudioEvent::Error { .. })),
        "unexpected audio errors: {recorded:?}"
    );
    engine.stop()?;
    Ok(())
}

#[test]
fn gapless_prefetch_transitions_without_silence_and_adopts_load() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    engine.set_volume(100)?;

    let wav_a = build_wav_pcm16(48_000, 2, &vec![16_384_i16; OUTLASTS_BUFFER]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-16_384_i16; 4_800 * 2]);

    engine.load(make_source(11, "audio/wav", &wav_a, true, 0))?;
    engine.prefetch(make_source(12, "audio/wav", &wav_b, true, 0))?;
    assert!(!engine.adopt(Id::from(12)));

    assert!(pump_at_playback_speed(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.contains(&AudioEvent::TrackEnded {
                track_id: Id::from(11),
            })
        }
    ));

    assert!(engine.adopt(Id::from(12)));

    assert!(pump_at_playback_speed(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.contains(&AudioEvent::TrackEnded {
                track_id: Id::from(12),
            })
        }
    ));

    let rendered = factory.total_rendered();
    let last_pos = rendered.iter().rposition(|&s| s > 0.25).unwrap_or(0);
    let first_neg = rendered
        .iter()
        .position(|&s| s < -0.25)
        .unwrap_or(rendered.len());
    assert!(last_pos > 0 && first_neg < rendered.len());
    assert_eq!(
        first_neg,
        last_pos + 1,
        "expected zero gap between track 11 and prefetched track 12 (last_pos={last_pos}, first_neg={first_neg})"
    );
    engine.stop()?;
    Ok(())
}

#[test]
fn replay_gain_switches_exactly_at_the_gapless_boundary() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));
    engine.set_volume(100)?;

    let wav_a = build_wav_pcm16(48_000, 2, &vec![16_384_i16; OUTLASTS_BUFFER]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-16_384_i16; 4_800 * 2]);
    engine.load(AudioSource {
        gain_linear: 0.5,
        ..make_source(15, "audio/wav", &wav_a, true, 0)
    })?;
    engine.prefetch(AudioSource {
        gain_linear: 1.5,
        ..make_source(16, "audio/wav", &wav_b, true, 0)
    })?;

    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.contains(&AudioEvent::TrackEnded {
                track_id: Id::from(16),
            })
        }
    ));

    let rendered = factory.total_rendered();
    let first_b = rendered
        .iter()
        .position(|&s| s < -0.1)
        .unwrap_or(rendered.len());
    assert!(first_b > 0 && first_b < rendered.len());
    for &sample in rendered[..first_b].iter().filter(|s| s.abs() > 1e-4) {
        assert!(
            (sample - 0.25).abs() < 0.01,
            "track A must keep its own gain up to the boundary, got {sample}"
        );
    }
    for &sample in rendered[first_b..].iter().filter(|s| s.abs() > 1e-4) {
        assert!(
            (sample + 0.75).abs() < 0.01,
            "track B must use its own gain from its first sample, got {sample}"
        );
    }
    engine.stop()?;
    Ok(())
}

#[test]
fn gain_update_reaches_the_prefetched_track_by_id() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));
    engine.set_volume(100)?;

    let wav_a = build_wav_pcm16(48_000, 2, &vec![16_384_i16; OUTLASTS_BUFFER]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-16_384_i16; 4_800 * 2]);
    engine.load(make_source(17, "audio/wav", &wav_a, true, 0))?;
    engine.prefetch(make_source(18, "audio/wav", &wav_b, true, 0))?;
    engine.set_gain_linear(Id::from(18), 0.5)?;
    engine.set_gain_linear(Id::from(99), 0.1)?;

    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.contains(&AudioEvent::TrackEnded {
                track_id: Id::from(18),
            })
        }
    ));

    let rendered = factory.total_rendered();
    let first_b = rendered
        .iter()
        .position(|&s| s < -0.1)
        .unwrap_or(rendered.len());
    assert!(first_b > 0 && first_b < rendered.len());
    for &sample in rendered[..first_b].iter().filter(|s| s.abs() > 1e-4) {
        assert!(
            (sample - 0.5).abs() < 0.01,
            "playing track must keep its gain, got {sample}"
        );
    }
    for &sample in rendered[first_b..].iter().filter(|s| s.abs() > 1e-4) {
        assert!(
            (sample + 0.25).abs() < 0.01,
            "prefetched track must use the updated gain, got {sample}"
        );
    }
    engine.stop()?;
    Ok(())
}

#[test]
fn mid_track_gain_change_ramps_without_a_jump() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));
    engine.set_volume(100)?;

    let wav = build_wav_pcm16(48_000, 2, &vec![8_192_i16; 48_000 * 2]);
    engine.load(make_source(19, "audio/wav", &wav, true, 0))?;
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline && !factory.total_rendered().iter().any(|s| *s > 0.1) {
        let _ = factory.pump_samples(256);
        thread::sleep(Duration::from_millis(2));
    }
    engine.set_gain_linear(Id::from(19), 2.0)?;

    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.contains(&AudioEvent::TrackEnded {
                track_id: Id::from(19),
            })
        }
    ));

    let audible: Vec<f32> = factory
        .total_rendered()
        .into_iter()
        .filter(|s| *s > 0.1)
        .collect();
    assert!(audible.iter().any(|s| (s - 0.25).abs() < 0.01));
    assert!(audible.iter().any(|s| (s - 0.5).abs() < 0.01));
    let max_step = audible
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_step < 0.01,
        "gain change must ramp, largest jump was {max_step}"
    );
    engine.stop()?;
    Ok(())
}

#[test]
fn unplayable_stream_reports_one_error_and_no_positions() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let track = Id::from(50);
    engine.load(make_source(50, "audio/mpeg", &[0x42_u8; 4_096], true, 0))?;
    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.iter()
                .any(|e| matches!(e, AudioEvent::Error { track_id, .. } if *track_id == track))
        }
    ));

    thread::sleep(Duration::from_millis(50));
    let recorded = events.lock().map_or_default(|g| g.clone());
    assert_eq!(
        recorded
            .iter()
            .filter(|e| matches!(e, AudioEvent::Error { .. }))
            .count(),
        1,
        "a failed load must report exactly one error: {recorded:?}"
    );
    assert!(
        !recorded
            .iter()
            .any(|e| matches!(e, AudioEvent::Position { .. })),
        "nothing may play from an unplayable stream: {recorded:?}"
    );
    engine.stop()?;
    Ok(())
}

fn seek_while_the_tail_drains(prefetch: bool) -> Result<Vec<AudioEvent>, CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let wav_a = build_wav_pcm16(48_000, 2, &vec![8_000; 9_600 * 2]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-8_000; 48_000 * 2]);
    engine.load(make_source(20, "audio/wav", &wav_a, true, 0))?;
    if prefetch {
        engine.prefetch(make_source(21, "audio/wav", &wav_b, true, 0))?;
    }
    thread::sleep(Duration::from_secs(1));
    engine.seek(Id::from(20), 100)?;
    thread::sleep(Duration::from_millis(50));
    let reloaded = events.lock().is_ok_and(|g| {
        g.contains(&AudioEvent::ReloadRequired {
            track_id: Id::from(20),
            position_ms: 100,
        })
    });
    assert!(
        reloaded,
        "seek after the end must reach the reload path: {:?}",
        events.lock().map_or_default(|g| g.clone())
    );
    engine.seek(Id::from(21), 100)?;
    thread::sleep(Duration::from_millis(50));
    engine.stop()?;
    Ok(events.lock().map_or_default(|g| g.clone()))
}

#[test]
fn seek_during_the_gapless_tail_asks_to_reload_the_draining_track() -> Result<(), CoreError> {
    let events = seek_while_the_tail_drains(true)?;
    assert!(
        !events.iter().any(|ev| matches!(
            ev,
            AudioEvent::Position { track_id, .. } | AudioEvent::ReloadRequired { track_id, .. }
                if *track_id == Id::from(21)
        )),
        "the prefetched track must not be sought: {events:?}"
    );
    Ok(())
}

#[test]
fn seek_after_eof_without_prefetch_asks_to_reload() -> Result<(), CoreError> {
    let events = seek_while_the_tail_drains(false)?;
    assert!(
        !events.iter().any(
            |ev| matches!(ev, AudioEvent::Position { track_id, .. } if *track_id != Id::from(20))
        ),
        "no other track may be played: {events:?}"
    );
    Ok(())
}

#[test]
fn output_switch_during_a_stalled_read_is_answered_promptly() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 48_000 * 2]);
    let (tx, rx) = std::sync::mpsc::channel();
    engine.load(AudioSource {
        track_id: Id::from(43),
        content_type: Some("audio/wav".to_owned()),
        content_length: None,
        start_ms: 0,
        gain_linear: 1.0,
        reader: Box::new(StallAfterReader {
            first: Some(Bytes::copy_from_slice(&wav[..44 + 40_000])),
            rx,
        }),
    })?;

    let playing = |events: &Arc<Mutex<Vec<AudioEvent>>>| {
        events
            .lock()
            .is_ok_and(|g| g.iter().any(|ev| matches!(ev, AudioEvent::Position { .. })))
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !playing(&events) {
        let _ = factory.pump_samples(1_024);
        thread::sleep(Duration::from_millis(2));
    }
    assert!(playing(&events), "playback did not start");

    engine.set_output_device(Some("device-b".to_owned()))?;
    let saw_reload = |events: &Arc<Mutex<Vec<AudioEvent>>>| {
        events.lock().is_ok_and(|g| {
            g.iter().any(|ev| {
                matches!(ev, AudioEvent::ReloadRequired { track_id, .. } if *track_id == Id::from(43))
            })
        })
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !saw_reload(&events) {
        let _ = factory.pump_samples(1_024);
        thread::sleep(Duration::from_millis(2));
    }
    let answered = saw_reload(&events);
    let _ = tx.send(());
    assert!(
        answered,
        "the worker must answer while the decoder is stalled on the network"
    );
    Ok(())
}

#[test]
fn seek_jumps_to_target_region_and_pause_outputs_silence() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let mut samples = vec![8_192_i16; 24_000 * 2];
    samples.extend(vec![-24_576_i16; 24_000 * 2]);
    let wav = build_wav_pcm16(48_000, 2, &samples);

    engine.load(make_source(20, "audio/wav", &wav, true, 0))?;
    engine.seek(Id::from(20), 600)?;

    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.iter().any(|e| {
                matches!(
                    e,
                    AudioEvent::Position { track_id, position_ms }
                        if *track_id == Id::from(20) && *position_ms >= 590
                )
            })
        }
    ));

    let mut negative_seen = false;
    for _ in 0..40 {
        let block = factory.pump_samples(512);
        if block.iter().any(|&s| s < -0.5) {
            negative_seen = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(negative_seen, "expected post-seek samples near -0.75");

    engine.pause()?;
    thread::sleep(Duration::from_millis(20));
    let silent = factory.pump_samples(512);
    assert!(
        silent.iter().all(|&s| s.abs() < f32::EPSILON),
        "paused output must emit silence"
    );

    engine.resume()?;
    thread::sleep(Duration::from_millis(20));
    let mut resumed_seen = false;
    for _ in 0..40 {
        let block = factory.pump_samples(512);
        if block.iter().any(|&s| s < -0.5) {
            resumed_seen = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(resumed_seen, "resumed output must continue decoding");

    engine.stop()?;
    Ok(())
}

#[test]
fn stop_cancels_and_drops_active_stream_reader() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let dropped = Arc::new(AtomicBool::new(false));
    let wav = build_wav_pcm16(48_000, 2, &vec![4_096_i16; 96_000 * 2]);
    let chunks: VecDeque<Bytes> = wav.chunks(512).map(Bytes::copy_from_slice).collect();
    let reader = Box::new(ChunkedReader {
        chunks,
        dropped: Some(Arc::clone(&dropped)),
    });
    engine.load(AudioSource {
        track_id: Id::from(30),
        content_type: Some("audio/ogg; codecs=opus".to_owned()),
        content_length: None,
        start_ms: 0,
        gain_linear: 1.0,
        reader,
    })?;

    thread::sleep(Duration::from_millis(25));
    engine.stop()?;

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !dropped.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        dropped.load(Ordering::SeqCst),
        "stream reader should drop on stop"
    );
    Ok(())
}

struct StalledReader {
    rx: std::sync::mpsc::Receiver<()>,
}

impl AudioStreamReader for StalledReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        let _ = self.rx.recv_timeout(Duration::from_secs(10));
        Ok(None)
    }
}

struct StallAfterReader {
    first: Option<Bytes>,
    rx: std::sync::mpsc::Receiver<()>,
}

impl AudioStreamReader for StallAfterReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        if let Some(first) = self.first.take() {
            return Ok(Some(first));
        }
        let _ = self.rx.recv_timeout(Duration::from_secs(10));
        Ok(None)
    }
}

#[test]
fn stop_during_a_stalled_packet_read_returns_promptly() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let mut ogg = build_ogg_opus_fixture();
    let packet = [0xFC_u8, 0xFF, 0xFE];
    for seq in 3..12 {
        push_ogg_page(
            &mut ogg,
            0x00,
            2_880 * u64::from(seq),
            1,
            seq,
            &[&packet, &packet, &packet],
        );
    }
    let (tx, rx) = std::sync::mpsc::channel();
    engine.load(AudioSource {
        track_id: Id::from(41),
        content_type: Some("audio/ogg; codecs=opus".to_owned()),
        content_length: None,
        start_ms: 0,
        gain_linear: 1.0,
        reader: Box::new(StallAfterReader {
            first: Some(Bytes::copy_from_slice(&ogg[..ogg.len() - 2])),
            rx,
        }),
    })?;
    let deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < deadline {
        let _ = factory.pump_samples(1_024);
        thread::sleep(Duration::from_millis(2));
    }
    assert!(!factory.total_rendered().is_empty(), "probe did not finish");

    let (done_tx, done_rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = engine.stop();
        drop(engine);
        let _ = done_tx.send(());
    });
    let finished = done_rx.recv_timeout(Duration::from_millis(500)).is_ok();
    let _ = tx.send(());

    assert!(finished, "stop+drop hung on a stalled packet read");
    let recorded = events.lock().map_or_default(|g| g.clone());
    assert!(
        !recorded
            .iter()
            .any(|ev| matches!(ev, AudioEvent::Error { .. })),
        "intentional cancel must not emit AudioEvent::Error: {recorded:?}"
    );
    Ok(())
}

#[test]
fn network_stall_reports_buffering_and_pause_is_instant() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 48_000 * 2]);
    let (tx, rx) = std::sync::mpsc::channel();
    engine.load(AudioSource {
        track_id: Id::from(42),
        content_type: Some("audio/wav".to_owned()),
        content_length: None,
        start_ms: 0,
        gain_linear: 1.0,
        reader: Box::new(StallAfterReader {
            first: Some(Bytes::copy_from_slice(&wav[..44 + 40_000])),
            rx,
        }),
    })?;

    let buffering = AudioEvent::Buffering {
        track_id: Id::from(42),
        buffering: true,
    };
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline && !events.lock().is_ok_and(|g| g.contains(&buffering)) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        events.lock().is_ok_and(|g| g.contains(&buffering)),
        "stall did not report buffering"
    );

    assert!(
        factory.pump_samples(1_024).iter().any(|s| s.abs() > 0.0),
        "buffered audio should still play during the stall"
    );
    engine.pause()?;
    assert!(
        factory.pump_samples(1_024).iter().all(|s| *s == 0.0),
        "pause must silence output while the worker is blocked"
    );

    let _ = tx.send(());
    let cleared = AudioEvent::Buffering {
        track_id: Id::from(42),
        buffering: false,
    };
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline && !events.lock().is_ok_and(|g| g.contains(&cleared)) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        events.lock().is_ok_and(|g| g.contains(&cleared)),
        "buffering must clear once the worker resumes"
    );
    engine.stop()?;
    Ok(())
}

#[test]
fn stall_in_a_gaplessly_promoted_track_reports_buffering() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let wav_a = build_wav_pcm16(48_000, 2, &vec![8_000; OUTLASTS_BUFFER]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-8_000; 48_000 * 2]);
    let (tx, rx) = std::sync::mpsc::channel();
    engine.load(make_source(13, "audio/wav", &wav_a, true, 0))?;
    engine.prefetch(AudioSource {
        track_id: Id::from(14),
        content_type: Some("audio/wav".to_owned()),
        content_length: None,
        start_ms: 0,
        gain_linear: 1.0,
        reader: Box::new(StallAfterReader {
            first: Some(Bytes::copy_from_slice(&wav_b[..44 + 40_000])),
            rx,
        }),
    })?;

    let stalled = pump_until(&factory, &events, Duration::from_secs(2), |ev| {
        ev.contains(&AudioEvent::Buffering {
            track_id: Id::from(14),
            buffering: true,
        })
    });
    let _ = tx.send(());
    assert!(stalled, "promoted track stall did not report buffering");
    engine.stop()?;
    Ok(())
}

#[test]
fn stalled_probe_cancels_immediately_on_stop_and_drop() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let (tx, rx) = std::sync::mpsc::channel();
    engine.load(AudioSource {
        track_id: Id::from(40),
        content_type: Some("audio/flac".to_owned()),
        content_length: None,
        start_ms: 0,
        gain_linear: 1.0,
        reader: Box::new(StalledReader { rx }),
    })?;

    thread::sleep(Duration::from_millis(25));
    let started = Instant::now();
    engine.stop()?;
    drop(engine);
    let elapsed = started.elapsed();
    let _ = tx.send(());

    assert!(
        elapsed < Duration::from_secs(1),
        "stop+drop hung on stalled probe for {elapsed:?}"
    );
    let recorded = events.lock().map_or_default(|g| g.clone());
    assert!(
        !recorded
            .iter()
            .any(|ev| matches!(ev, AudioEvent::Error { .. })),
        "intentional cancel must not emit AudioEvent::Error: {recorded:?}"
    );
    Ok(())
}

#[test]
fn non_seekable_decoder_seeks_forward_accurately_and_requests_reload_backward()
-> Result<(), CoreError> {
    let mut samples = vec![8_000_i16; 24_000];
    samples.extend(vec![-16_384_i16; 24_000]);
    let wav = build_wav_pcm16(48_000, 1, &samples);
    let source = make_source(76, "audio/wav", &wav, false, 0);
    let mut decoder = TrackDecoder::open(source)?;

    let outcome = decoder.seek(600)?;
    match outcome {
        SeekOutcome::Sought(actual_ms) => {
            assert!(
                actual_ms.abs_diff(600) <= 1,
                "expected seek near 600 ms, got {actual_ms} ms"
            );
        }
        SeekOutcome::ReloadRequired => panic!("forward seek should not require reload"),
    }

    let chunk = decoder
        .next_packet()?
        .ok_or_else(|| CoreError::Audio("expected samples after forward seek".to_owned()))?;
    assert!(
        (chunk.samples[0] + 0.5).abs() < 1e-3,
        "expected second-half amplitude -0.5, got {}",
        chunk.samples[0]
    );

    assert_eq!(decoder.seek(200)?, SeekOutcome::ReloadRequired);
    assert_eq!(decoder.seek(0)?, SeekOutcome::ReloadRequired);

    match decoder.seek(5_000)? {
        SeekOutcome::Sought(actual_ms) => {
            assert!(
                actual_ms.abs_diff(1_000) <= 1,
                "expected EOF clamp near 1000 ms, got {actual_ms} ms"
            );
        }
        SeekOutcome::ReloadRequired => panic!("forward seek past EOF should not require reload"),
    }
    assert!(decoder.next_packet()?.is_none());
    Ok(())
}

#[test]
fn oversized_wav_seeks_forward_and_reloads_on_backward_seek() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let stream_config = StreamConfig {
        seekable: 16 * 1024,
        ..StreamConfig::default()
    };
    let engine = AudioEngine::with_output_factory_and_stream_config(
        Arc::clone(&factory) as Arc<dyn OutputFactory>,
        stream_config,
    );
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let wav = build_wav_pcm16(48_000, 2, &vec![6_000_i16; 48_000 * 2 * 2]);
    assert!(wav.len() > stream_config.seekable);

    let track_id = Id::from(77);
    engine.load(make_source(77, "audio/wav", &wav, true, 0))?;
    assert!(
        pump_until(&factory, &events, Duration::from_secs(3), |ev| {
            ev.iter().any(|e| {
                matches!(
                    e,
                    AudioEvent::Position {
                        track_id: id,
                        ..
                    } if *id == track_id
                )
            })
        }),
        "track never started playing"
    );

    engine.seek(track_id, 1_200)?;
    assert!(
        pump_until(&factory, &events, Duration::from_secs(3), |ev| {
            ev.iter().any(|e| {
                matches!(
                    e,
                    AudioEvent::Position {
                        track_id: id,
                        position_ms,
                    } if *id == track_id && position_ms.abs_diff(1_200) <= 50
                )
            })
        }),
        "forward seek on oversized stream did not land near 1200 ms: {:?}",
        events.lock().map_or_default(|g| g.clone())
    );

    engine.seek(track_id, 400)?;
    assert!(
        pump_until(&factory, &events, Duration::from_secs(3), |ev| {
            ev.contains(&AudioEvent::ReloadRequired {
                track_id,
                position_ms: 400,
            })
        }),
        "backward seek on oversized stream did not request reload: {:?}",
        events.lock().map_or_default(|g| g.clone())
    );

    engine.load(make_source(77, "audio/wav", &wav, true, 0))?;
    engine.seek(track_id, 400)?;
    assert!(
        pump_until(&factory, &events, Duration::from_secs(3), |ev| {
            ev.iter().any(|e| {
                matches!(
                    e,
                    AudioEvent::Position {
                        track_id: id,
                        position_ms,
                    } if *id == track_id && position_ms.abs_diff(400) <= 50
                )
            })
        }),
        "reloaded backward seek did not land near 400 ms: {:?}",
        events.lock().map_or_default(|g| g.clone())
    );
    assert!(
        pump_until(&factory, &events, Duration::from_secs(3), |ev| {
            ev.contains(&AudioEvent::TrackEnded { track_id })
        }),
        "reloaded oversized stream did not finish"
    );

    let recorded = events.lock().map_or_default(|g| g.clone());
    assert!(
        !recorded
            .iter()
            .any(|ev| matches!(ev, AudioEvent::Error { .. })),
        "unexpected audio errors during oversized seek: {recorded:?}"
    );
    engine.stop()?;
    Ok(())
}

#[test]
fn output_buffer_length_sets_the_ring_capacity() {
    let config = crate::output::OutputConfig {
        sample_rate: 48_000,
        channels: 2,
    };
    assert_eq!(config.ring_capacity(500), 48_000);
    assert_eq!(config.ring_capacity(100), 9_600);
    assert_eq!(config.ring_capacity(1), 4_096);
}

#[test]
fn audio_options_default_to_the_settings_defaults() {
    let settings = claveso_core::UserSettings::default();
    assert_eq!(
        crate::AudioOptions::from_settings(&settings),
        crate::AudioOptions::default()
    );
}

#[test]
fn switching_the_output_device_reopens_output_and_reloads_the_heard_track() -> Result<(), CoreError>
{
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 48_000 * 2 * 10]);
    engine.load(make_source(30, "audio/wav", &wav, true, 0))?;
    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| ev
            .iter()
            .any(|e| matches!(e, AudioEvent::Position { position_ms, .. } if *position_ms > 0))
    ));

    engine.set_output_device(Some("USB DAC".to_owned()))?;
    let reloaded = |ev: &[AudioEvent]| {
        ev.iter().find_map(|e| match e {
            AudioEvent::ReloadRequired {
                track_id,
                position_ms,
            } if *track_id == Id::from(30) => Some(*position_ms),
            _ => None,
        })
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut position = None;
    while Instant::now() < deadline && position.is_none() {
        thread::sleep(Duration::from_millis(5));
        position = events.lock().ok().and_then(|g| reloaded(&g));
    }
    assert!(
        position.is_some_and(|ms| ms > 0),
        "no reload at the heard position"
    );

    engine.load(make_source(30, "audio/wav", &wav, true, 0))?;
    let deadline = Instant::now() + Duration::from_secs(3);
    let reopened = || {
        factory.sessions.lock().is_ok_and(|g| {
            g.len() == 2
                && g.last()
                    .is_some_and(|s| s.device.as_deref() == Some("USB DAC"))
        })
    };
    while Instant::now() < deadline && !reopened() {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(reopened(), "the next load must open the chosen device");
    engine.stop()?;
    Ok(())
}

#[test]
fn decode_error_drops_the_stream_so_later_seeks_do_not_reload() -> Result<(), CoreError> {
    let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
    let engine = AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
    let events: Arc<Mutex<Vec<AudioEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |ev| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(ev);
        }
    }));

    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 48_000 * 2]);
    let mut source = make_source(31, "audio/wav", &wav, false, 0);
    source.reader = Box::new(FailingReader {
        chunks: VecDeque::from(vec![Bytes::copy_from_slice(&wav[..2_048])]),
        failed: false,
    });
    engine.load(source)?;

    let track = Id::from(31);
    assert!(pump_until(
        &factory,
        &events,
        Duration::from_secs(3),
        |ev| {
            ev.iter()
                .any(|e| matches!(e, AudioEvent::Error { track_id, .. } if *track_id == track))
        }
    ));

    let mark = events.lock().map_or(0, |g| g.len());
    engine.seek(track, 1_000)?;
    let _ = factory.pump_samples(4_096);
    thread::sleep(Duration::from_millis(100));
    let _ = factory.pump_samples(4_096);
    let after = events.lock().map_or_default(|g| g[mark..].to_vec());
    assert!(
        !after
            .iter()
            .any(|e| matches!(e, AudioEvent::ReloadRequired { .. })),
        "a stream dropped by a decode error must not request a reload: {after:?}"
    );
    engine.stop()?;
    Ok(())
}
