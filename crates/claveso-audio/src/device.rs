use std::sync::Arc;

use claveso_core::{CoreError, OutputDevice, OutputKind};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    DeviceType, ErrorKind, FromSample, InterfaceType, SampleFormat, SizedSample, Stream,
    StreamConfig,
};
use rtrb::{Consumer, RingBuffer};

use crate::output::{
    ActiveOutput, GainAtomics, OutputConfig, OutputFactory, OutputShared, render_output_callback,
};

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

        Ok(ActiveOutput::new(
            output_config,
            producer,
            shared,
            Some(stream),
        ))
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
    let mut current_gain = data_shared.volume_linear();

    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                render_output_callback(data, &mut consumer, &data_shared, &mut current_gain);
            },
            move |err| {
                if !matches!(
                    err.kind(),
                    ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
                ) {
                    err_shared.report_stream_error();
                }
            },
            None,
        )
        .map_err(|err| CoreError::Audio(format!("failed to build audio output stream: {err}")))
}

#[cfg(test)]
mod tests {
    use claveso_core::OutputKind;
    use cpal::{DeviceType, InterfaceType};

    use super::output_kind;

    #[test]
    fn output_kind_prefers_headphones_then_the_connection() {
        let cases = [
            (
                DeviceType::Headphones,
                InterfaceType::Bluetooth,
                OutputKind::Headphones,
            ),
            (
                DeviceType::Unknown,
                InterfaceType::Bluetooth,
                OutputKind::Bluetooth,
            ),
            (
                DeviceType::Speaker,
                InterfaceType::Hdmi,
                OutputKind::Display,
            ),
            (DeviceType::Unknown, InterfaceType::Usb, OutputKind::Usb),
            (
                DeviceType::Unknown,
                InterfaceType::Network,
                OutputKind::Network,
            ),
            (
                DeviceType::Unknown,
                InterfaceType::Aggregate,
                OutputKind::Virtual,
            ),
            (
                DeviceType::Speaker,
                InterfaceType::BuiltIn,
                OutputKind::Speakers,
            ),
            (
                DeviceType::Unknown,
                InterfaceType::Unknown,
                OutputKind::Other,
            ),
        ];
        for (device, interface, kind) in cases {
            assert_eq!(
                output_kind(device, interface),
                kind,
                "{device:?} over {interface:?}"
            );
        }
    }
}
