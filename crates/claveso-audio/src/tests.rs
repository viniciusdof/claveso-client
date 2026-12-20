use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bytes::Bytes;
use claveso_core::protocol::Id;
use claveso_core::{AudioBackend, AudioEvent, AudioSource, AudioStreamReader, CoreError};

use crate::AudioEngine;
use crate::controller::EngineCommand;
use crate::decode::{SeekOutcome, TrackDecoder};
use crate::output::OutputFactory;
use crate::output::test_support::CaptureOutputFactory;
use crate::stream::StreamConfig;
use crate::worker::decoder::{DecodeLink, Decoder};
use crate::worker::{AudioWorker, Step};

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
        transcoded: false,
        gain_linear: 1.0,
        reader: ChunkedReader::from_bytes(bytes, 1_024),
    }
}

type Events = Arc<Mutex<Vec<AudioEvent>>>;

const PATIENCE: Duration = Duration::from_secs(20);
const MAX_PUMPS: usize = 2_000;
const PUMP_SAMPLES: usize = 960;

fn record_events(engine: &AudioEngine) -> Events {
    let events = Events::default();
    let sink_events = Arc::clone(&events);
    engine.set_event_sink(Arc::new(move |event| {
        if let Ok(mut guard) = sink_events.lock() {
            guard.push(event);
        }
    }));
    events
}

fn recorded(events: &Events) -> Vec<AudioEvent> {
    events.lock().map_or_default(|guard| guard.clone())
}

fn is_error(event: &AudioEvent) -> bool {
    matches!(event, AudioEvent::Error { .. })
}

fn ended(track_id: i64) -> AudioEvent {
    AudioEvent::TrackEnded {
        track_id: Id::from(track_id),
    }
}

fn buffering(track_id: i64, buffering: bool) -> AudioEvent {
    AudioEvent::Buffering {
        track_id: Id::from(track_id),
        buffering,
    }
}

fn wait_for(mut ready: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + PATIENCE;
    while !ready() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(2));
    }
    true
}

struct SteppedPlayer {
    engine: AudioEngine,
    commands: Receiver<EngineCommand>,
    worker: AudioWorker,
    decoder: Decoder,
    factory: Arc<CaptureOutputFactory>,
    events: Events,
    now: Instant,
}

impl SteppedPlayer {
    fn new() -> Self {
        Self::with_stream_config(StreamConfig {
            stall_after: Duration::from_hours(1),
            ..StreamConfig::default()
        })
    }

    fn with_stream_config(stream_config: StreamConfig) -> Self {
        let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
        let (engine, commands) = AudioEngine::connect();
        let (link, decoder) = DecodeLink::connect();
        let now = Instant::now();
        let worker = AudioWorker::new(
            Arc::clone(&factory) as Arc<dyn OutputFactory>,
            stream_config,
            Arc::clone(&engine.controls),
            link,
            now,
        );
        let events = record_events(&engine);
        engine.controls.gain.set_volume(100);
        Self {
            engine,
            commands,
            worker,
            decoder,
            factory,
            events,
            now,
        }
    }

    fn settle(&mut self) {
        loop {
            let worker = self.worker.step(&self.commands, self.now);
            let decoder = self.decoder.step();
            if worker != Step::Worked && decoder != Step::Worked {
                return;
            }
        }
    }

    fn pump(&mut self, samples: usize) -> Vec<f32> {
        self.settle();
        let rendered = self.factory.pump_samples(samples);
        let played_ms = self.factory.config.samples_to_ms(samples as u64);
        self.now += Duration::from_millis(played_ms);
        self.settle();
        rendered
    }

    fn play_until(&mut self, mut done: impl FnMut(&[AudioEvent]) -> bool) -> bool {
        self.settle();
        for _ in 0..MAX_PUMPS {
            if done(&self.events()) {
                return true;
            }
            let _ = self.pump(PUMP_SAMPLES);
        }
        false
    }

    fn play_to_end_of(&mut self, track_id: i64) -> bool {
        self.play_until(|events| events.contains(&ended(track_id)))
    }

    fn events(&self) -> Vec<AudioEvent> {
        recorded(&self.events)
    }
}

struct LivePlayer {
    engine: AudioEngine,
    factory: Arc<CaptureOutputFactory>,
    events: Events,
}

impl LivePlayer {
    fn new() -> Self {
        let factory = Arc::new(CaptureOutputFactory::new(48_000, 2));
        let engine =
            AudioEngine::with_output_factory(Arc::clone(&factory) as Arc<dyn OutputFactory>);
        let events = record_events(&engine);
        Self {
            engine,
            factory,
            events,
        }
    }

    fn wait_for_event(&self, matches: impl Fn(&AudioEvent) -> bool) -> bool {
        wait_for(|| recorded(&self.events).iter().any(&matches))
    }

    fn shuts_down_promptly(self) -> bool {
        let (done_tx, done_rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = self.engine.stop();
            drop(self.engine);
            let _ = done_tx.send(());
        });
        done_rx.recv_timeout(PATIENCE).is_ok()
    }
}

struct StallingReader {
    first: Option<Bytes>,
    stalled: Arc<AtomicBool>,
    release: Receiver<Bytes>,
}

impl AudioStreamReader for StallingReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        if let Some(first) = self.first.take() {
            return Ok(Some(first));
        }
        self.stalled.store(true, Ordering::SeqCst);
        Ok(self.release.recv().ok())
    }
}

struct Stall {
    release: Sender<Bytes>,
    reached: Arc<AtomicBool>,
}

fn stalling_source(track_id: i64, content_type: &str, first: &[u8]) -> (AudioSource, Stall) {
    let (release, release_rx) = mpsc::channel();
    let reached = Arc::new(AtomicBool::new(false));
    let source = AudioSource {
        reader: Box::new(StallingReader {
            first: (!first.is_empty()).then(|| Bytes::copy_from_slice(first)),
            stalled: Arc::clone(&reached),
            release: release_rx,
        }),
        ..make_source(track_id, content_type, &[], false, 0)
    };
    (source, Stall { release, reached })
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
    let mut player = SteppedPlayer::new();
    let aac = build_adts_aac_fixture();
    player
        .engine
        .load(make_source(3, "audio/aac", &aac, false, 15_000))?;

    assert!(player.play_to_end_of(3));

    let events = player.events();
    assert!(
        !events.iter().any(is_error),
        "unexpected audio errors: {events:?}"
    );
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
    let mut player = SteppedPlayer::new();
    let wav = build_wav_pcm16(44_100, 2, &vec![16_384_i16; 4_410 * 2]);
    player.engine.load(AudioSource {
        gain_linear: 0.5,
        ..make_source(1, "audio/wav", &wav, true, 0)
    })?;

    assert!(player.play_to_end_of(1));

    let rendered = player.factory.total_rendered();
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
    let events = player.events();
    assert!(
        !events.contains(&buffering(1, true)),
        "normal load should not emit spurious buffering: {events:?}"
    );
    Ok(())
}

#[test]
fn ogg_opus_live_transcode_decodes_end_to_end() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::new();
    let ogg_opus = build_ogg_opus_fixture();
    player.engine.load(make_source(
        2,
        "audio/ogg; codecs=opus",
        &ogg_opus,
        false,
        30_000,
    ))?;

    assert!(player.play_to_end_of(2));

    let events = player.events();
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            AudioEvent::Position {
                track_id,
                position_ms
            } if *track_id == Id::from(2) && *position_ms >= 30_000
        )),
        "expected position anchored at start_ms=30_000, events={events:?}"
    );
    assert!(
        !events.iter().any(is_error),
        "unexpected audio errors: {events:?}"
    );
    Ok(())
}

#[test]
fn gapless_prefetch_transitions_without_silence_and_adopts_load() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::new();
    let wav_a = build_wav_pcm16(48_000, 2, &vec![16_384_i16; 4_800 * 2]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-16_384_i16; 4_800 * 2]);
    player
        .engine
        .load(make_source(11, "audio/wav", &wav_a, true, 0))?;
    player
        .engine
        .prefetch(make_source(12, "audio/wav", &wav_b, true, 0))?;
    player.settle();
    assert!(!player.engine.adopt(Id::from(12)));

    assert!(player.play_to_end_of(11));
    assert!(player.engine.adopt(Id::from(12)));
    assert!(player.play_to_end_of(12));

    let rendered = player.factory.total_rendered();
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
    Ok(())
}

#[test]
fn replay_gain_switches_exactly_at_the_gapless_boundary() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::new();

    let wav_a = build_wav_pcm16(48_000, 2, &vec![16_384_i16; 4_800 * 2]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-16_384_i16; 4_800 * 2]);
    player.engine.load(AudioSource {
        gain_linear: 0.5,
        ..make_source(15, "audio/wav", &wav_a, true, 0)
    })?;
    player.engine.prefetch(AudioSource {
        gain_linear: 1.5,
        ..make_source(16, "audio/wav", &wav_b, true, 0)
    })?;

    assert!(player.play_to_end_of(16));

    let rendered = player.factory.total_rendered();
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
    Ok(())
}

#[test]
fn gain_update_reaches_the_prefetched_track_by_id() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::new();

    let wav_a = build_wav_pcm16(48_000, 2, &vec![16_384_i16; 4_800 * 2]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-16_384_i16; 4_800 * 2]);
    player
        .engine
        .load(make_source(17, "audio/wav", &wav_a, true, 0))?;
    player
        .engine
        .prefetch(make_source(18, "audio/wav", &wav_b, true, 0))?;
    player.engine.set_gain_linear(Id::from(18), 0.5)?;
    player.engine.set_gain_linear(Id::from(99), 0.1)?;

    assert!(player.play_to_end_of(18));

    let rendered = player.factory.total_rendered();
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
    Ok(())
}

#[test]
fn mid_track_gain_change_ramps_without_a_jump() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::new();

    let wav = build_wav_pcm16(48_000, 2, &vec![8_192_i16; 48_000 * 2]);
    player
        .engine
        .load(make_source(19, "audio/wav", &wav, true, 0))?;
    assert!(player.pump(256).iter().any(|s| *s > 0.1));
    player.engine.set_gain_linear(Id::from(19), 2.0)?;

    assert!(player.play_to_end_of(19));

    let audible: Vec<f32> = player
        .factory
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
    Ok(())
}

#[test]
fn unplayable_stream_reports_one_error_and_no_positions() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::new();
    player
        .engine
        .load(make_source(50, "audio/mpeg", &[0x42_u8; 4_096], true, 0))?;
    let _ = player.pump(PUMP_SAMPLES);

    let events = player.events();
    assert!(
        matches!(events.as_slice(), [AudioEvent::Error { track_id, .. }] if *track_id == Id::from(50)),
        "a failed load must report exactly one error and nothing else: {events:?}"
    );
    Ok(())
}

fn seek_while_the_tail_drains(prefetch: bool) -> Result<Vec<AudioEvent>, CoreError> {
    let mut player = SteppedPlayer::new();
    let wav_a = build_wav_pcm16(48_000, 2, &vec![8_000; 9_600 * 2]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-8_000; 48_000 * 2]);
    player
        .engine
        .load(make_source(20, "audio/wav", &wav_a, true, 0))?;
    if prefetch {
        player
            .engine
            .prefetch(make_source(21, "audio/wav", &wav_b, true, 0))?;
    }
    player.settle();
    player.engine.seek(Id::from(20), 100)?;
    player.settle();
    let events = player.events();
    assert!(
        events.contains(&AudioEvent::ReloadRequired {
            track_id: Id::from(20),
            position_ms: 100,
        }),
        "seek after the end must reach the reload path: {events:?}"
    );
    player.engine.seek(Id::from(21), 100)?;
    player.settle();
    Ok(player.events())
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
    let player = LivePlayer::new();
    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 48_000 * 2]);
    let (source, stall) = stalling_source(43, "audio/wav", &wav[..44 + 40_000]);
    player.engine.load(source)?;
    assert!(
        player.wait_for_event(|ev| matches!(ev, AudioEvent::Position { .. })),
        "playback did not start"
    );
    assert!(
        player.wait_for_event(|ev| *ev == buffering(43, true)),
        "the decoder did not stall"
    );

    player
        .engine
        .set_output_device(Some("device-b".to_owned()))?;
    assert!(
        player.wait_for_event(|ev| {
            matches!(ev, AudioEvent::ReloadRequired { track_id, .. } if *track_id == Id::from(43))
        }),
        "the worker must answer while the decoder is stalled on the network"
    );
    drop(stall);
    Ok(())
}

#[test]
fn seek_jumps_to_target_region_and_pause_outputs_silence() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::new();
    let mut samples = vec![8_192_i16; 24_000 * 2];
    samples.extend(vec![-24_576_i16; 24_000 * 2]);
    let wav = build_wav_pcm16(48_000, 2, &samples);

    player
        .engine
        .load(make_source(20, "audio/wav", &wav, true, 0))?;
    player.engine.seek(Id::from(20), 600)?;
    player.settle();
    let events = player.events();
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            AudioEvent::Position { track_id, position_ms }
                if *track_id == Id::from(20) && *position_ms >= 590
        )),
        "expected a position after the seek target: {events:?}"
    );

    let after_seek = player.pump(512);
    assert!(
        after_seek.iter().all(|&s| s < -0.5),
        "expected post-seek samples near -0.75"
    );

    player.engine.pause()?;
    let silent = player.pump(512);
    assert!(
        silent.iter().all(|&s| s.abs() < f32::EPSILON),
        "paused output must emit silence"
    );

    player.engine.resume()?;
    let resumed = player.pump(512);
    assert!(
        resumed.iter().all(|&s| s < -0.5),
        "resumed output must continue where it paused"
    );
    Ok(())
}

#[test]
fn stop_cancels_and_drops_active_stream_reader() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::with_stream_config(StreamConfig {
        ring: 16 * 1024,
        stall_after: Duration::from_hours(1),
        ..StreamConfig::default()
    });
    let dropped = Arc::new(AtomicBool::new(false));
    let wav = build_wav_pcm16(48_000, 2, &vec![4_096_i16; 96_000 * 2]);
    player.engine.load(AudioSource {
        reader: Box::new(ChunkedReader {
            chunks: wav.chunks(512).map(Bytes::copy_from_slice).collect(),
            dropped: Some(Arc::clone(&dropped)),
        }),
        ..make_source(30, "audio/wav", &[], false, 0)
    })?;
    player.settle();
    assert!(
        !dropped.load(Ordering::SeqCst),
        "the reader must still be waiting for buffer space"
    );

    player.engine.stop()?;
    player.settle();
    assert!(
        wait_for(|| dropped.load(Ordering::SeqCst)),
        "stream reader should drop on stop"
    );
    Ok(())
}

#[test]
fn engine_threads_play_a_track_to_the_end() -> Result<(), CoreError> {
    let player = LivePlayer::new();
    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 4_800 * 2]);
    player
        .engine
        .load(make_source(60, "audio/wav", &wav, true, 0))?;

    assert!(wait_for(|| {
        let _ = player.factory.pump_samples(PUMP_SAMPLES);
        recorded(&player.events).contains(&ended(60))
    }));
    let heard = player
        .factory
        .total_rendered()
        .iter()
        .filter(|s| s.abs() > 0.1)
        .count();
    assert_eq!(heard, 4_800 * 2);
    Ok(())
}

#[test]
fn stop_during_a_stalled_packet_read_returns_promptly() -> Result<(), CoreError> {
    let player = LivePlayer::new();
    let mut ogg = build_ogg_opus_fixture();
    let packet = [0xFC_u8, 0xFF, 0xFE];
    for seq in 3..6 {
        push_ogg_page(
            &mut ogg,
            0x00,
            2_880 * u64::from(seq),
            1,
            seq,
            &[&packet, &packet, &packet],
        );
    }
    let (source, stall) = stalling_source(41, "audio/ogg; codecs=opus", &ogg[..ogg.len() - 2]);
    player.engine.load(source)?;
    assert!(
        wait_for(|| player.factory.sessions.lock().is_ok_and(|g| !g.is_empty())),
        "probe did not finish"
    );
    assert!(
        player.wait_for_event(|ev| *ev == buffering(41, true)),
        "the packet read did not stall"
    );

    let events = Arc::clone(&player.events);
    let finished = player.shuts_down_promptly();
    drop(stall);

    assert!(finished, "stop+drop hung on a stalled packet read");
    let events = recorded(&events);
    assert!(
        !events.iter().any(is_error),
        "intentional cancel must not emit AudioEvent::Error: {events:?}"
    );
    Ok(())
}

#[test]
fn network_stall_reports_buffering_and_pause_is_instant() -> Result<(), CoreError> {
    let player = LivePlayer::new();
    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 48_000 * 2]);
    let (source, stall) = stalling_source(42, "audio/wav", &wav[..44 + 40_000]);
    player.engine.load(source)?;
    assert!(
        player.wait_for_event(|ev| *ev == buffering(42, true)),
        "stall did not report buffering"
    );

    assert!(
        wait_for(|| player
            .factory
            .pump_samples(1_024)
            .iter()
            .any(|s| s.abs() > 0.0)),
        "buffered audio should still play during the stall"
    );
    player.engine.pause()?;
    assert!(
        player.factory.pump_samples(1_024).iter().all(|s| *s == 0.0),
        "pause must silence output while the worker is blocked"
    );

    player.engine.resume()?;
    let last_buffering = || {
        recorded(&player.events)
            .into_iter()
            .rfind(|ev| matches!(ev, AudioEvent::Buffering { .. }))
    };
    assert!(
        wait_for(|| {
            let rendered = player.factory.pump_samples(1_024);
            rendered.iter().all(|s| *s == 0.0) && last_buffering() == Some(buffering(42, true))
        }),
        "an empty buffer must report buffering"
    );

    let before = player.events.lock().map_or(0, |events| events.len());
    let _ = stall
        .release
        .send(Bytes::copy_from_slice(&wav[44 + 40_000..]));
    assert!(
        wait_for(|| {
            let _ = player.factory.pump_samples(1_024);
            recorded(&player.events)[before..].contains(&buffering(42, false))
        }),
        "buffering must clear once the network recovers"
    );
    Ok(())
}

#[test]
fn stall_in_a_gaplessly_promoted_track_reports_buffering() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::with_stream_config(StreamConfig {
        stall_after: Duration::from_millis(1),
        ..StreamConfig::default()
    });
    let wav_a = build_wav_pcm16(48_000, 2, &vec![8_000; 4_800 * 2]);
    let wav_b = build_wav_pcm16(48_000, 2, &vec![-8_000; 48_000 * 2]);
    let (source, stall) = stalling_source(14, "audio/wav", &wav_b[..44 + 40_000]);
    player
        .engine
        .load(make_source(13, "audio/wav", &wav_a, true, 0))?;
    player.engine.prefetch(source)?;
    let _ = player.worker.step(&player.commands, player.now);
    assert!(wait_for(|| stall.reached.load(Ordering::SeqCst)));
    assert!(!player.events().contains(&buffering(14, true)));

    let events = Arc::clone(&player.events);
    let observer = thread::spawn(move || {
        let reported = wait_for(|| recorded(&events).contains(&buffering(14, true)));
        drop(stall);
        reported
    });
    player.settle();
    assert!(
        observer.join().is_ok_and(|reported| reported),
        "promoted track stall did not report buffering"
    );
    Ok(())
}

#[test]
fn stalled_probe_cancels_immediately_on_stop_and_drop() -> Result<(), CoreError> {
    let player = LivePlayer::new();
    let (source, stall) = stalling_source(40, "audio/flac", &[]);
    player.engine.load(source)?;
    assert!(
        player.wait_for_event(|ev| *ev == buffering(40, true)),
        "the probe did not stall"
    );

    let events = Arc::clone(&player.events);
    let finished = player.shuts_down_promptly();
    drop(stall);

    assert!(finished, "stop+drop hung on a stalled probe");
    let events = recorded(&events);
    assert!(
        !events.iter().any(is_error),
        "intentional cancel must not emit AudioEvent::Error: {events:?}"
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
    let stream_config = StreamConfig {
        seekable: 16 * 1024,
        stall_after: Duration::from_hours(1),
        ..StreamConfig::default()
    };
    let mut player = SteppedPlayer::with_stream_config(stream_config);
    let wav = build_wav_pcm16(48_000, 2, &vec![6_000_i16; 48_000 * 2 * 2]);
    assert!(wav.len() > stream_config.seekable);

    let track_id = Id::from(77);
    let near = |events: &[AudioEvent], target: u64| {
        events.iter().any(|ev| {
            matches!(
                ev,
                AudioEvent::Position { track_id: id, position_ms }
                    if *id == track_id && position_ms.abs_diff(target) <= 50
            )
        })
    };
    player
        .engine
        .load(make_source(77, "audio/wav", &wav, true, 0))?;
    player.settle();
    assert!(near(&player.events(), 0), "track never started playing");

    player.engine.seek(track_id, 1_200)?;
    player.settle();
    assert!(
        near(&player.events(), 1_200),
        "forward seek on oversized stream did not land near 1200 ms: {:?}",
        player.events()
    );

    player.engine.seek(track_id, 400)?;
    player.settle();
    assert!(
        player.events().contains(&AudioEvent::ReloadRequired {
            track_id,
            position_ms: 400,
        }),
        "backward seek on oversized stream did not request reload: {:?}",
        player.events()
    );

    player
        .engine
        .load(make_source(77, "audio/wav", &wav, true, 0))?;
    player.engine.seek(track_id, 400)?;
    player.settle();
    assert!(
        near(&player.events(), 400),
        "reloaded backward seek did not land near 400 ms: {:?}",
        player.events()
    );
    assert!(
        player.play_to_end_of(77),
        "reloaded oversized stream did not finish"
    );

    let events = player.events();
    assert!(
        !events.iter().any(is_error),
        "unexpected audio errors during oversized seek: {events:?}"
    );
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
    let mut player = SteppedPlayer::new();
    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 48_000 * 2 * 10]);
    player
        .engine
        .load(make_source(30, "audio/wav", &wav, true, 0))?;
    for _ in 0..30 {
        let _ = player.pump(PUMP_SAMPLES);
    }

    player
        .engine
        .set_output_device(Some("USB DAC".to_owned()))?;
    player.settle();
    let events = player.events();
    assert!(
        events.contains(&AudioEvent::ReloadRequired {
            track_id: Id::from(30),
            position_ms: 300,
        }),
        "no reload at the heard position: {events:?}"
    );

    player
        .engine
        .load(make_source(30, "audio/wav", &wav, true, 0))?;
    player.settle();
    let devices: Vec<Option<String>> = player
        .factory
        .sessions
        .lock()
        .map_or_default(|g| g.iter().map(|session| session.device.clone()).collect());
    assert_eq!(
        devices,
        [None, Some("USB DAC".to_owned())],
        "the next load must open the chosen device"
    );
    Ok(())
}

#[test]
fn decode_error_drops_the_stream_so_later_seeks_do_not_reload() -> Result<(), CoreError> {
    let mut player = SteppedPlayer::new();
    let wav = build_wav_pcm16(48_000, 2, &vec![8_000; 48_000 * 2]);
    let mut source = make_source(31, "audio/wav", &wav, false, 0);
    source.reader = Box::new(FailingReader {
        chunks: VecDeque::from(vec![Bytes::copy_from_slice(&wav[..2_048])]),
        failed: false,
    });
    player.engine.load(source)?;
    player.settle();
    assert!(player.events().iter().any(is_error));

    let mark = player.events().len();
    player.engine.seek(Id::from(31), 1_000)?;
    let _ = player.pump(4_096);
    let after = player.events()[mark..].to_vec();
    assert!(
        !after
            .iter()
            .any(|e| matches!(e, AudioEvent::ReloadRequired { .. })),
        "a stream dropped by a decode error must not request a reload: {after:?}"
    );
    Ok(())
}
