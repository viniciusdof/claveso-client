use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use claveso_core::{CoreError, OutputDevice, OutputKind};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    DeviceType, ErrorKind, FromSample, InterfaceType, Sample, SampleFormat, SizedSample, Stream,
    StreamConfig,
};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::resample::apply_gain_and_clamp;

pub(crate) const DEFAULT_BUFFER_MS: u32 = 500;
const GAIN_RAMP_STEP: f32 = 0.002;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutputConfig {
    pub(crate) sample_rate: u32,
    pub(crate) channels: usize,
}

impl OutputConfig {
    #[must_use]
    pub(crate) fn samples_to_ms(self, samples: u64) -> u64 {
        let samples_per_sec = u64::from(self.sample_rate.max(1))
            .saturating_mul(u64::try_from(self.channels.max(1)).unwrap_or(1));
        let millis = u128::from(samples).saturating_mul(1_000) / u128::from(samples_per_sec);
        u64::try_from(millis).unwrap_or(u64::MAX)
    }

    #[must_use]
    pub(crate) fn ring_capacity(self, buffer_ms: u32) -> usize {
        let frames = (u64::from(self.sample_rate.max(1)) * u64::from(buffer_ms)) / 1_000;
        let samples = frames.saturating_mul(u64::try_from(self.channels.max(1)).unwrap_or(1));
        usize::try_from(samples).unwrap_or(48_000).max(4_096)
    }
}

#[must_use]
pub(crate) fn volume_percent_to_linear(volume: u8) -> f32 {
    let clamped = f32::from(volume.min(100)) / 100.0;
    clamped * clamped
}

pub(crate) struct GainAtomics {
    volume_bits: AtomicU32,
    user_paused: AtomicBool,
}

impl Default for GainAtomics {
    fn default() -> Self {
        Self {
            volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            user_paused: AtomicBool::new(false),
        }
    }
}

impl GainAtomics {
    pub(crate) fn set_user_paused(&self, paused: bool) {
        self.user_paused.store(paused, Ordering::Release);
    }

    pub(crate) fn user_paused(&self) -> bool {
        self.user_paused.load(Ordering::Acquire)
    }

    pub(crate) fn set_volume(&self, volume: u8) {
        self.volume_bits.store(
            volume_percent_to_linear(volume.min(100)).to_bits(),
            Ordering::Release,
        );
    }

    #[inline]
    pub(crate) fn volume_linear(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }
}

/// Lock-free state shared between the decoder thread and the real-time output callback.
pub(crate) struct OutputShared {
    gain: Arc<GainAtomics>,
    paused: AtomicBool,
    consumed_samples: AtomicU64,
    discard_until: AtomicU64,
    underrun: AtomicBool,
    stream_error: AtomicBool,
}

impl OutputShared {
    pub(crate) fn new(gain: Arc<GainAtomics>) -> Self {
        Self {
            gain,
            paused: AtomicBool::new(true),
            consumed_samples: AtomicU64::new(0),
            discard_until: AtomicU64::new(0),
            underrun: AtomicBool::new(false),
            stream_error: AtomicBool::new(false),
        }
    }

    pub(crate) fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    pub(crate) fn consumed_samples(&self) -> u64 {
        self.consumed_samples.load(Ordering::Acquire)
    }

    pub(crate) fn discard_before(&self, produced_total: u64) {
        self.discard_until.store(produced_total, Ordering::Release);
        self.underrun.store(false, Ordering::Release);
    }

    pub(crate) fn is_underrun(&self) -> bool {
        self.underrun.load(Ordering::Acquire)
    }

    pub(crate) fn has_stream_error(&self) -> bool {
        self.stream_error.load(Ordering::Acquire)
    }
}

/// Active audio output pipeline owned exclusively by the audio worker thread.
pub(crate) struct ActiveOutput {
    pub(crate) config: OutputConfig,
    pub(crate) producer: Producer<f32>,
    pub(crate) shared: Arc<OutputShared>,
    pub(crate) produced_samples: u64,
    _stream: OutputHandle,
}

impl ActiveOutput {
    pub(crate) fn flush_queued(&self) {
        self.shared.discard_before(self.produced_samples);
    }
}

pub(crate) enum OutputHandle {
    Cpal(#[allow(dead_code, reason = "kept alive for the lifetime of the audio output")] Stream),
    #[cfg(test)]
    Headless,
}

/// Abstraction creating an audio output sink (`cpal` in production, headless in tests).
pub(crate) trait OutputFactory: Send + Sync {
    fn open(
        &self,
        device: Option<&str>,
        preferred: OutputConfig,
        gain: Arc<GainAtomics>,
    ) -> Result<ActiveOutput, CoreError>;
}

/// Production [`OutputFactory`] opening a named or the default `cpal` output device.
pub(crate) struct CpalOutputFactory {
    pub(crate) buffer_ms: u32,
}

pub(crate) fn list_output_devices() -> Result<Vec<OutputDevice>, CoreError> {
    let host = cpal::default_host();
    let default_id = host
        .default_output_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.to_string());
    Ok(identified_output_devices(&host)?
        .into_iter()
        .filter_map(|(id, device)| {
            let description = device.description().ok()?;
            Some(OutputDevice {
                is_default: default_id.as_deref() == Some(id.as_str()),
                kind: output_kind(description.device_type(), description.interface_type()),
                name: description.name().to_owned(),
                id,
            })
        })
        .collect())
}

pub(crate) fn output_kind(device: DeviceType, interface: InterfaceType) -> OutputKind {
    match (device, interface) {
        (
            DeviceType::Headphones
            | DeviceType::Headset
            | DeviceType::Earpiece
            | DeviceType::HearingAid,
            _,
        ) => OutputKind::Headphones,
        (DeviceType::Virtual, _) | (_, InterfaceType::Virtual | InterfaceType::Aggregate) => {
            OutputKind::Virtual
        }
        (_, InterfaceType::Bluetooth) => OutputKind::Bluetooth,
        (_, InterfaceType::Hdmi | InterfaceType::DisplayPort) => OutputKind::Display,
        (_, InterfaceType::Usb | InterfaceType::Thunderbolt | InterfaceType::FireWire) => {
            OutputKind::Usb
        }
        (_, InterfaceType::Network) => OutputKind::Network,
        (DeviceType::Speaker, _) | (_, InterfaceType::BuiltIn) => OutputKind::Speakers,
        _ => OutputKind::Other,
    }
}

fn identified_output_devices(host: &cpal::Host) -> Result<Vec<(String, cpal::Device)>, CoreError> {
    let devices = host
        .output_devices()
        .map_err(|err| CoreError::Audio(format!("failed to list audio output devices: {err}")))?;
    Ok(devices
        .filter_map(|device| Some((device.id().ok()?.to_string(), device)))
        .collect())
}

fn find_output_device(host: &cpal::Host, wanted: Option<&str>) -> Result<cpal::Device, CoreError> {
    let Some(wanted) = wanted else {
        return host.default_output_device().ok_or_else(|| {
            CoreError::Audio("no default audio output device available".to_owned())
        });
    };
    identified_output_devices(host)?
        .into_iter()
        .find(|(id, _)| id == wanted)
        .map(|(_, device)| device)
        .ok_or_else(|| {
            CoreError::Audio(format!(
                "audio output device \"{wanted}\" is not connected; choose another in Devices"
            ))
        })
}

impl OutputFactory for CpalOutputFactory {
    fn open(
        &self,
        device: Option<&str>,
        preferred: OutputConfig,
        gain: Arc<GainAtomics>,
    ) -> Result<ActiveOutput, CoreError> {
        let host = cpal::default_host();
        let device = find_output_device(&host, device)?;
        let supported = device
            .default_output_config()
            .map_err(|err| CoreError::Audio(format!("failed to query output config: {err}")))?;

        let sample_format = supported.sample_format();
        let mut config: StreamConfig = supported.into();
        if config.sample_rate == 0 {
            config.sample_rate = preferred.sample_rate.max(44_100);
        }
        let output_config = OutputConfig {
            sample_rate: config.sample_rate,
            channels: usize::from(config.channels).max(1),
        };

        let (producer, consumer) =
            RingBuffer::<f32>::new(output_config.ring_capacity(self.buffer_ms));
        let shared = Arc::new(OutputShared::new(gain));
        let stream = match sample_format {
            SampleFormat::F32 => build_cpal_stream::<f32>(&device, config, consumer, &shared)?,
            SampleFormat::F64 => build_cpal_stream::<f64>(&device, config, consumer, &shared)?,
            SampleFormat::I16 => build_cpal_stream::<i16>(&device, config, consumer, &shared)?,
            SampleFormat::I32 => build_cpal_stream::<i32>(&device, config, consumer, &shared)?,
            SampleFormat::U16 => build_cpal_stream::<u16>(&device, config, consumer, &shared)?,
            SampleFormat::U32 => build_cpal_stream::<u32>(&device, config, consumer, &shared)?,
            SampleFormat::I8 => build_cpal_stream::<i8>(&device, config, consumer, &shared)?,
            SampleFormat::U8 => build_cpal_stream::<u8>(&device, config, consumer, &shared)?,
            other => {
                return Err(CoreError::Audio(format!(
                    "unsupported output sample format: {other:?}"
                )));
            }
        };
        stream.play().map_err(|err| {
            CoreError::Audio(format!("failed to start audio output stream: {err}"))
        })?;

        Ok(ActiveOutput {
            config: output_config,
            producer,
            shared,
            produced_samples: 0,
            _stream: OutputHandle::Cpal(stream),
        })
    }
}

fn build_cpal_stream<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut consumer: Consumer<f32>,
    shared: &Arc<OutputShared>,
) -> Result<Stream, CoreError>
where
    T: SizedSample + FromSample<f32>,
{
    let data_shared = Arc::clone(shared);
    let err_shared = Arc::clone(shared);
    let mut current_gain = data_shared.gain.volume_linear();

    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                render_output_callback(data, &mut consumer, &data_shared, &mut current_gain);
            },
            move |err| {
                // Avoid allocations or logging on the real-time error callback thread.
                if !matches!(
                    err.kind(),
                    ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
                ) {
                    err_shared.stream_error.store(true, Ordering::Release);
                }
            },
            None,
        )
        .map_err(|err| CoreError::Audio(format!("failed to build audio output stream: {err}")))
}

/// Lock-free, allocation-free PCM render loop executed inside the real-time audio callback.
pub(crate) fn render_output_callback<T>(
    data: &mut [T],
    consumer: &mut Consumer<f32>,
    shared: &OutputShared,
    current_gain: &mut f32,
) where
    T: Sample + FromSample<f32>,
{
    let mut total_read = shared.consumed_samples.load(Ordering::Relaxed);
    let discard_until = shared.discard_until.load(Ordering::Acquire);
    while total_read < discard_until {
        let to_drop = usize::try_from(discard_until - total_read).unwrap_or(usize::MAX);
        let available = consumer.slots();
        let n = to_drop.min(available);
        if n == 0 {
            break;
        }
        if let Ok(chunk) = consumer.read_chunk(n) {
            let dropped = chunk.len();
            chunk.commit_all();
            total_read = total_read.saturating_add(dropped as u64);
        } else {
            break;
        }
    }

    if shared.paused.load(Ordering::Acquire) || shared.gain.user_paused() {
        for sample in data.iter_mut() {
            *sample = T::EQUILIBRIUM;
        }
        shared.underrun.store(false, Ordering::Release);
        shared.consumed_samples.store(total_read, Ordering::Release);
        return;
    }

    let target_gain = shared.gain.volume_linear();
    let mut written = 0;
    while written < data.len() {
        let remaining = data.len() - written;
        let available = consumer.slots();
        let take = remaining.min(available);
        if take == 0 {
            break;
        }
        let Ok(chunk) = consumer.read_chunk(take) else {
            break;
        };
        let (first, second) = chunk.as_slices();
        for &raw in first.iter().chain(second.iter()) {
            *current_gain = step_gain(*current_gain, target_gain);
            let scaled = apply_gain_and_clamp(raw, *current_gain);
            data[written] = T::from_sample(scaled);
            written += 1;
        }
        let read_count = first.len() + second.len();
        chunk.commit_all();
        total_read = total_read.saturating_add(read_count as u64);
    }

    if written < data.len() {
        for sample in &mut data[written..] {
            *sample = T::EQUILIBRIUM;
        }
        shared.underrun.store(true, Ordering::Release);
    } else {
        shared.underrun.store(false, Ordering::Release);
    }
    shared.consumed_samples.store(total_read, Ordering::Release);
}

#[inline]
pub(crate) fn step_gain(current: f32, target: f32) -> f32 {
    let diff = target - current;
    if diff.abs() <= GAIN_RAMP_STEP {
        target
    } else if diff > 0.0 {
        current + GAIN_RAMP_STEP
    } else {
        current - GAIN_RAMP_STEP
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::Mutex;

    use super::*;

    pub(crate) struct CaptureOutputFactory {
        pub(crate) config: OutputConfig,
        pub(crate) sessions: Arc<Mutex<Vec<CaptureSession>>>,
    }

    pub(crate) struct CaptureSession {
        pub(crate) device: Option<String>,
        consumer: Consumer<f32>,
        shared: Arc<OutputShared>,
        current_gain: f32,
        pub(crate) rendered: Vec<f32>,
    }

    impl CaptureOutputFactory {
        pub(crate) fn new(sample_rate: u32, channels: usize) -> Self {
            Self {
                config: OutputConfig {
                    sample_rate,
                    channels,
                },
                sessions: Arc::new(Mutex::new(Vec::new())),
            }
        }

        pub(crate) fn pump_samples(&self, count: usize) -> Vec<f32> {
            let mut out = vec![0.0_f32; count];
            if let Ok(mut guard) = self.sessions.lock()
                && let Some(session) = guard.last_mut()
            {
                render_output_callback(
                    &mut out,
                    &mut session.consumer,
                    &session.shared,
                    &mut session.current_gain,
                );
                session.rendered.extend_from_slice(&out);
            }
            out
        }

        pub(crate) fn total_rendered(&self) -> Vec<f32> {
            self.sessions
                .lock()
                .ok()
                .and_then(|guard| guard.last().map(|s| s.rendered.clone()))
                .unwrap_or_default()
        }
    }

    impl OutputFactory for CaptureOutputFactory {
        fn open(
            &self,
            device: Option<&str>,
            _preferred: OutputConfig,
            gain: Arc<GainAtomics>,
        ) -> Result<ActiveOutput, CoreError> {
            let (producer, consumer) =
                RingBuffer::<f32>::new(self.config.ring_capacity(DEFAULT_BUFFER_MS));
            let shared = Arc::new(OutputShared::new(gain));
            let current_gain = shared.gain.volume_linear();
            if let Ok(mut guard) = self.sessions.lock() {
                guard.push(CaptureSession {
                    device: device.map(str::to_owned),
                    consumer,
                    shared: Arc::clone(&shared),
                    current_gain,
                    rendered: Vec::new(),
                });
            }
            Ok(ActiveOutput {
                config: self.config,
                producer,
                shared,
                produced_samples: 0,
                _stream: OutputHandle::Headless,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_curve_maps_bounds_and_midpoint() {
        assert!((volume_percent_to_linear(0)).abs() < f32::EPSILON);
        assert!((volume_percent_to_linear(50) - 0.25).abs() < f32::EPSILON);
        assert!((volume_percent_to_linear(100) - 1.0).abs() < f32::EPSILON);
        assert!((volume_percent_to_linear(250) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn render_callback_discards_stale_samples_without_dropping_new_ones() {
        let gain = Arc::new(GainAtomics::default());
        let shared = OutputShared::new(gain);
        shared.set_paused(false);
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(32);

        for sample in [0.1_f32, 0.2, 0.3, 0.4] {
            let _ = producer.push(sample);
        }
        shared.discard_before(4);
        for sample in [0.8_f32, 0.9] {
            let _ = producer.push(sample);
        }

        let mut out = [0.0_f32; 2];
        let mut current_gain = 1.0;
        render_output_callback(&mut out, &mut consumer, &shared, &mut current_gain);
        assert!((out[0] - 0.8).abs() < 1e-6);
        assert!((out[1] - 0.9).abs() < 1e-6);
        assert_eq!(shared.consumed_samples(), 6);
    }
}
