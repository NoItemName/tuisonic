//! The sound card through cpal. Only finding it needs real hardware.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rusonic_cli_domain::Reason;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

use crate::output::{Backend, Controls, Output, Renderer, is_fatal, wire};

/// The default output device at its default configuration.
pub(crate) struct Cpal;

impl Backend for Cpal {
    fn open(&self, controls: &Arc<Controls>) -> Result<Output, Reason> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or(Reason::NoOutputDevice)?;
        open_on(&device, controls)
    }
}

/// Opens and starts a stream on `device` in its default format.
pub(crate) fn open_on<D: DeviceTrait>(
    device: &D,
    controls: &Arc<Controls>,
) -> Result<Output, Reason>
where
    D::Stream: 'static,
{
    let supported = device
        .default_output_config()
        .map_err(|e| Reason::Other(e.to_string()))?;
    let config = supported.config();
    let (rate, channels) = (config.sample_rate, usize::from(config.channels));
    let (ring, renderer) = wire(controls, rate, channels);
    let dead = Arc::new(AtomicBool::new(false));
    let d = dead.clone();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<D, f32>(device, config, d, renderer),
        SampleFormat::F64 => build::<D, f64>(device, config, d, renderer),
        SampleFormat::I16 => build::<D, i16>(device, config, d, renderer),
        SampleFormat::U16 => build::<D, u16>(device, config, d, renderer),
        SampleFormat::I32 => build::<D, i32>(device, config, d, renderer),
        other => Err(Reason::UnsupportedSampleFormat(other.to_string())),
    }?;
    stream.play().map_err(|e| Reason::Other(e.to_string()))?;
    Ok(Output {
        ring,
        rate,
        channels,
        dead,
        _stream: Box::new(stream),
    })
}

fn build<D: DeviceTrait, T: SizedSample + FromSample<f32>>(
    device: &D,
    config: StreamConfig,
    dead: Arc<AtomicBool>,
    mut renderer: Renderer,
) -> Result<D::Stream, Reason> {
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _| renderer.render(out),
            move |e| {
                if is_fatal(e.kind()) {
                    dead.store(true, Ordering::SeqCst);
                }
            },
            None,
        )
        .map_err(|e| e.to_string().into())
}
