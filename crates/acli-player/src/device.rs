//! The sound card through cpal. Only what needs real hardware lives here.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::output::{Backend, Controls, Output, Renderer, is_fatal, wire};

/// The default output device at its default configuration.
pub(crate) struct Cpal;

impl Backend for Cpal {
    fn open(&self, controls: &Arc<Controls>) -> Result<Output, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no output device")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let config = supported.config();
        let (rate, channels) = (config.sample_rate, usize::from(config.channels));
        let (ring, renderer) = wire(controls, rate, channels);
        let dead = Arc::new(AtomicBool::new(false));
        let d = dead.clone();
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, config, d, renderer),
            SampleFormat::F64 => build::<f64>(&device, config, d, renderer),
            SampleFormat::I16 => build::<i16>(&device, config, d, renderer),
            SampleFormat::U16 => build::<u16>(&device, config, d, renderer),
            SampleFormat::I32 => build::<i32>(&device, config, d, renderer),
            other => Err(format!("unsupported sample format {other}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Output {
            ring,
            rate,
            channels,
            dead,
            _stream: Box::new(stream),
        })
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    dead: Arc<AtomicBool>,
    mut renderer: Renderer,
) -> Result<Stream, String> {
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
        .map_err(|e| e.to_string())
}
