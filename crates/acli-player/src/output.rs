//! The cpal stream and its realtime callback.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

/// Number of recent mono samples kept for visualisation.
pub(crate) const TAP: usize = 16384;

/// State shared with the callback, all lock-free.
pub(crate) struct Controls {
    /// Volume from 0 to 1, as f32 bits.
    pub(crate) volume: AtomicU32,
    pub(crate) paused: AtomicBool,
    /// Bumped to discard everything queued.
    pub(crate) flush: AtomicU64,
    /// Last flush the callback has carried out.
    pub(crate) flushed: AtomicU64,
    /// Frames taken from the ring since the stream was opened.
    pub(crate) consumed: AtomicU64,
    /// Callbacks so far; standing still means the device went away silently.
    pub(crate) beats: AtomicU64,
    tap: Box<[AtomicU32]>,
    tap_at: AtomicUsize,
}

impl Controls {
    pub(crate) fn new(volume: f32) -> Self {
        Self {
            volume: AtomicU32::new(volume.to_bits()),
            paused: AtomicBool::new(false),
            flush: AtomicU64::new(0),
            flushed: AtomicU64::new(0),
            consumed: AtomicU64::new(0),
            beats: AtomicU64::new(0),
            tap: (0..TAP).map(|_| AtomicU32::new(0)).collect(),
            tap_at: AtomicUsize::new(0),
        }
    }

    pub(crate) fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    /// Copies the latest samples, oldest first.
    pub(crate) fn read_tap(&self, out: &mut [f32]) {
        let n = out.len().min(TAP);
        let end = self.tap_at.load(Ordering::Acquire);
        let (pad, tail) = out.split_at_mut(out.len() - n);
        pad.fill(0.0);
        for (i, s) in tail.iter_mut().enumerate() {
            let at = end.wrapping_sub(n - i) % TAP;
            *s = f32::from_bits(self.tap[at].load(Ordering::Relaxed));
        }
    }
}

/// An open output stream and the producing end of its ring.
pub(crate) struct Output {
    /// Interleaved samples in the device layout.
    pub(crate) ring: rtrb::Producer<f32>,
    pub(crate) rate: u32,
    pub(crate) channels: usize,
    /// This stream stopped working. Per stream, so a late error from a
    /// replaced one cannot condemn its successor.
    pub(crate) dead: Arc<AtomicBool>,
    _stream: Stream,
}

/// Opens the default output device at its default configuration, with a one second ring.
pub(crate) fn open(controls: &Arc<Controls>) -> Result<Output, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no output device")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let (rate, channels) = (config.sample_rate, usize::from(config.channels));
    let (ring, consumer) = rtrb::RingBuffer::new(rate as usize * channels);
    controls.consumed.store(0, Ordering::SeqCst);
    let dead = Arc::new(AtomicBool::new(false));
    let (c, d) = (controls.clone(), dead.clone());
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, c, d, consumer),
        SampleFormat::F64 => build::<f64>(&device, config, c, d, consumer),
        SampleFormat::I16 => build::<i16>(&device, config, c, d, consumer),
        SampleFormat::U16 => build::<u16>(&device, config, c, d, consumer),
        SampleFormat::I32 => build::<i32>(&device, config, c, d, consumer),
        other => Err(format!("unsupported sample format {other}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Output {
        ring,
        rate,
        channels,
        dead,
        _stream: stream,
    })
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    controls: Arc<Controls>,
    dead: Arc<AtomicBool>,
    mut ring: rtrb::Consumer<f32>,
) -> Result<Stream, String> {
    let channels = usize::from(config.channels).max(1);
    // A full volume swing takes 10 ms.
    let step = 100.0 / config.sample_rate.max(1) as f32;
    let mut gain = controls.volume().powi(3);
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _| {
                controls.beats.fetch_add(1, Ordering::Relaxed);
                let flush = controls.flush.load(Ordering::Acquire);
                if flush != controls.flushed.load(Ordering::Relaxed) {
                    let mut dropped = 0;
                    while ring.pop().is_ok() {
                        dropped += 1;
                    }
                    controls
                        .consumed
                        .fetch_add((dropped / channels) as u64, Ordering::Release);
                    controls.flushed.store(flush, Ordering::Release);
                }
                let paused = controls.paused.load(Ordering::Relaxed);
                let target = controls.volume().powi(3);
                let mut at = controls.tap_at.load(Ordering::Relaxed);
                let mut frames = 0;
                for frame in out.chunks_mut(channels) {
                    gain += (target - gain).clamp(-step, step);
                    let audible = !paused && ring.slots() >= channels;
                    let mut mono = 0.0;
                    for sample in frame.iter_mut() {
                        let v = if audible {
                            ring.pop().unwrap_or(0.0)
                        } else {
                            0.0
                        };
                        mono += v;
                        *sample = T::from_sample(v * gain);
                    }
                    frames += u64::from(audible);
                    if !paused {
                        controls.tap[at % TAP]
                            .store((mono / channels as f32).to_bits(), Ordering::Relaxed);
                        at = at.wrapping_add(1);
                    }
                }
                controls.tap_at.store(at, Ordering::Release);
                controls.consumed.fetch_add(frames, Ordering::Release);
            },
            move |e| {
                if !matches!(
                    e.kind(),
                    ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
                ) {
                    dead.store(true, Ordering::SeqCst);
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}
