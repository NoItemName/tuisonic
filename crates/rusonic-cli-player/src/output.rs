//! What runs inside the audio callback, and the seam to the device that calls it.
use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use cpal::{ErrorKind, FromSample, SizedSample};
use rusonic_cli_domain::Reason;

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
    /// Keeps the device playing until the output is dropped.
    pub(crate) _stream: Box<dyn Any>,
}

/// Where outputs come from: the sound card, or a fake one in tests.
pub(crate) trait Backend: Send {
    /// Opens an output that feeds itself from the ring of the returned value.
    fn open(&self, controls: &Arc<Controls>) -> Result<Output, Reason>;
}

/// The two ends of a new one second ring for a stream of the given format.
pub(crate) fn wire(
    controls: &Arc<Controls>,
    rate: u32,
    channels: usize,
) -> (rtrb::Producer<f32>, Renderer) {
    let (ring, consumer) = rtrb::RingBuffer::new(rate as usize * channels);
    controls.consumed.store(0, Ordering::SeqCst);
    let channels = channels.max(1);
    let renderer = Renderer {
        controls: controls.clone(),
        ring: consumer,
        channels,
        // A full volume swing takes 10 ms.
        step: 100.0 / rate.max(1) as f32,
        gain: controls.volume().powi(3),
    };
    (ring, renderer)
}

/// Whether a stream error means the stream is gone.
pub(crate) fn is_fatal(kind: ErrorKind) -> bool {
    !matches!(
        kind,
        ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
    )
}

/// The body of the audio callback.
pub(crate) struct Renderer {
    controls: Arc<Controls>,
    pub(crate) ring: rtrb::Consumer<f32>,
    channels: usize,
    step: f32,
    gain: f32,
}

impl Renderer {
    /// Fills one device buffer. Never blocks or allocates.
    pub(crate) fn render<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T]) {
        let controls = &*self.controls;
        let channels = self.channels;
        controls.beats.fetch_add(1, Ordering::Relaxed);
        // Read before `flush`: whoever unpauses after asking for a flush is obeyed in order.
        let paused = controls.paused.load(Ordering::Acquire);
        let flush = controls.flush.load(Ordering::Acquire);
        if flush != controls.flushed.load(Ordering::Relaxed) {
            let mut dropped = 0;
            while self.ring.pop().is_ok() {
                dropped += 1;
            }
            controls
                .consumed
                .fetch_add((dropped / channels) as u64, Ordering::Release);
            controls.flushed.store(flush, Ordering::Release);
        }
        let target = controls.volume().powi(3);
        let mut at = controls.tap_at.load(Ordering::Relaxed);
        let mut frames = 0;
        for frame in out.chunks_mut(channels) {
            self.gain += (target - self.gain).clamp(-self.step, self.step);
            let audible = !paused && self.ring.slots() >= channels;
            let mut mono = 0.0;
            for sample in frame.iter_mut() {
                let v = if audible {
                    self.ring.pop().unwrap_or(0.0)
                } else {
                    0.0
                };
                mono += v;
                *sample = T::from_sample(v * self.gain);
            }
            frames += u64::from(audible);
            if !paused {
                controls.tap[at % TAP].store((mono / channels as f32).to_bits(), Ordering::Relaxed);
                at = at.wrapping_add(1);
            }
        }
        controls.tap_at.store(at, Ordering::Release);
        controls.consumed.fetch_add(frames, Ordering::Release);
    }
}
