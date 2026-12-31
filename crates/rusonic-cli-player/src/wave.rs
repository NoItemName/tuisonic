//! Peaks of the whole audible track, decoded on the side from the same download.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rusonic_cli_domain::{Track, Waveform};

use crate::dec::Dec;
use crate::http::Tap;

const BUCKETS: usize = 1024;
/// Finished waveforms kept by token.
const KEPT: usize = 8;
/// The thread rests for `REST` after each `WORK` of decoding.
const WORK: Duration = Duration::from_millis(20);
const REST: Duration = Duration::from_millis(5);
/// Frames per block while the duration is unknown.
const BLOCK: u32 = 1024;
/// Level drawn at full height when a track is quieter than that.
const FLOOR: f32 = 0.25;

/// Where the waveform of the audible track is published.
pub(crate) type Shown = Arc<Mutex<Option<Arc<Waveform>>>>;
type Cache = Arc<Mutex<VecDeque<Arc<Waveform>>>>;

struct Running {
    tap: Tap,
    stop: Arc<AtomicBool>,
}

/// Keeps one analysis running for whatever is audible.
pub(crate) struct Waves {
    shown: Shown,
    cache: Cache,
    /// Shortest time between two publications.
    every: Duration,
    token: Option<u64>,
    /// The current token was served from the cache.
    cached: bool,
    running: Option<Running>,
}

impl Waves {
    pub(crate) fn new(shown: Shown, every: Duration) -> Self {
        Self {
            shown,
            cache: Cache::default(),
            every,
            token: None,
            cached: false,
            running: None,
        }
    }

    fn cancel(&mut self) {
        if let Some(r) = self.running.take() {
            r.stop.store(true, Relaxed);
        }
    }

    /// Called often with the audible track and its download, if already open.
    pub(crate) fn follow(&mut self, track: Option<&Track>, tap: Option<&Tap>) {
        let token = track.map(|t| t.token);
        if token != self.token {
            self.cancel();
            self.token = token;
            let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            let hit = cache.iter().find(|w| Some(w.token) == token).cloned();
            self.cached = hit.is_some();
            *self.shown.lock().unwrap_or_else(PoisonError::into_inner) = hit;
        }
        let (Some(track), Some(tap), false) = (track, tap, self.cached) else {
            return;
        };
        if self.running.as_ref().is_some_and(|r| r.tap.same(tap)) {
            return;
        }
        self.cancel();
        let stop = Arc::new(AtomicBool::new(false));
        self.running = Some(Running {
            tap: tap.clone(),
            stop: stop.clone(),
        });
        let job = Job {
            token: track.token,
            // A transcoded stream cannot tell its length: the library's serves
            // while it grows.
            stated: track.transcode.and(track.duration).map(|d| d.as_secs_f64()),
            shown: self.shown.clone(),
            cache: self.cache.clone(),
            every: self.every,
            stop,
        };
        let (tap, suffix) = (tap.clone(), track.suffix.clone());
        // Without the thread there is simply no waveform.
        let _ = thread::Builder::new()
            .name("rusonic-cli-wave".into())
            .spawn(move || job.run(&tap, suffix.as_deref()));
    }
}

impl Drop for Waves {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Clone, Copy, Default)]
struct Bin {
    squares: f64,
    samples: u32,
    peak: f32,
}

impl Bin {
    fn add(&mut self, frame: &[f32]) {
        for &v in frame {
            self.squares += f64::from(v * v);
            self.peak = self.peak.max(v.abs());
        }
        self.samples += frame.len() as u32;
    }

    fn merge(mut self, other: &Bin) -> Bin {
        self.squares += other.squares;
        self.samples += other.samples;
        self.peak = self.peak.max(other.peak);
        self
    }

    /// Mostly loudness, with enough peak to keep the transients visible.
    fn level(&self) -> f32 {
        if self.samples == 0 {
            return 0.0;
        }
        0.65 * (self.squares / f64::from(self.samples)).sqrt() as f32 + 0.35 * self.peak
    }
}

struct Job {
    token: u64,
    /// Length from the library, used when the stream states none.
    stated: Option<f64>,
    shown: Shown,
    cache: Cache,
    every: Duration,
    stop: Arc<AtomicBool>,
}

impl Job {
    /// Normalises by the loudest bin so far, never by less than `FLOOR`.
    fn waveform(&self, bins: &[Bin], known: usize) -> Arc<Waveform> {
        let mut peaks: Vec<f32> = bins.iter().map(Bin::level).collect();
        let top = peaks[..known].iter().fold(FLOOR, |a, &b| a.max(b));
        for (i, p) in peaks.iter_mut().enumerate() {
            *p = if i < known { (*p / top).min(1.0) } else { 0.0 };
        }
        Arc::new(Waveform {
            token: self.token,
            peaks,
            known,
        })
    }

    fn publish(&self, wave: Arc<Waveform>) {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        // A restarted analysis of the same track stays hidden until it catches up.
        let behind = shown
            .as_ref()
            .is_some_and(|s| s.token == wave.token && s.known > wave.known);
        // Checked under the lock, so a cancelled job cannot overwrite its successor.
        if !self.stop.load(Relaxed) && !behind {
            *shown = Some(wave);
        }
    }

    fn run(&self, tap: &Tap, suffix: Option<&str>) {
        let (source, mime) = tap.reader(self.stop.clone());
        // Decoding problems are reported by the playback side.
        let Ok(mut dec) = Dec::open(Box::new(source), &mime, suffix) else {
            return;
        };
        let exact = dec.duration_secs();
        let duration = exact.or(self.stated);
        let mut bins = vec![Bin::default(); BUCKETS];
        let mut blocks: Vec<Bin> = Vec::new();
        let (mut pcm, mut tmp) = (Vec::new(), Vec::new());
        let mut frame_at = 0u64;
        let (mut published, mut rested) = (Instant::now(), Instant::now());
        loop {
            if self.stop.load(Relaxed) {
                return;
            }
            match dec.next(&mut pcm, &mut tmp) {
                Ok(true) => {}
                Ok(false) => break,
                Err(_) => return,
            }
            let total = duration.map(|d| (d * f64::from(dec.rate)).max(1.0));
            for frame in pcm.chunks_exact(dec.channels.max(1)) {
                if let Some(total) = total {
                    let at = (frame_at as f64 / total * BUCKETS as f64) as usize;
                    bins[at.min(BUCKETS - 1)].add(frame);
                }
                // Without an exact length, the end is rebuilt from blocks.
                if exact.is_none() {
                    if frame_at.is_multiple_of(u64::from(BLOCK)) {
                        blocks.push(Bin::default());
                    }
                    if let Some(b) = blocks.last_mut() {
                        b.add(frame);
                    }
                }
                frame_at += 1;
            }
            if let Some(total) = total
                && published.elapsed() >= self.every
            {
                let known = ((frame_at as f64 / total * BUCKETS as f64) as usize).min(BUCKETS - 1);
                if known > 0 {
                    self.publish(self.waveform(&bins, known));
                    published = Instant::now();
                }
            }
            if rested.elapsed() >= WORK {
                thread::sleep(REST);
                rested = Instant::now();
            }
        }
        if frame_at == 0 {
            return;
        }
        if exact.is_none() {
            let n = blocks.len();
            for (i, bin) in bins.iter_mut().enumerate() {
                let from = i * n / BUCKETS;
                let to = ((i + 1) * n / BUCKETS).max(from + 1);
                *bin = blocks[from..to].iter().fold(Bin::default(), Bin::merge);
            }
        }
        let wave = self.waveform(&bins, BUCKETS);
        self.publish(wave.clone());
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.retain(|w| w.token != self.token);
        cache.push_front(wave);
        cache.truncate(KEPT);
    }
}
