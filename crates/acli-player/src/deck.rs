//! One thread per loaded track: download, decode and convert.
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::mpsc::{
    Receiver, Sender, SyncSender, TryRecvError, TrySendError, channel, sync_channel,
};
use std::thread;
use std::time::Duration;

use acli_domain::{Reason, ReplayGain, Track};
use symphonia::core::errors::{Error, SeekErrorKind};
use symphonia::core::formats::SeekMode;

use crate::convert::Convert;
use crate::dec::{self, Dec};
use crate::http::{Http, Progress, Seeking, Source, Tap};
use crate::transcoded::{Link, Transcoded};

/// Chunks decoded ahead of the output ring.
const AHEAD: usize = 4;

/// What a deck reports. Epochs tell stale audio from audio after the last seek.
pub(crate) enum Msg {
    Duration(Duration),
    /// ReplayGain figures of the file's tags, before any audio.
    Gain(ReplayGain),
    /// Access to the download, for analysis.
    Tap(Tap),
    /// Interleaved samples in the device format.
    Pcm(u32, Vec<f32>),
    End(u32),
    Failed(Reason),
}

/// The reason inside an I/O error of ours, or the error's own text.
pub(crate) fn io_reason(error: &io::Error) -> Reason {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Reason>())
        .cloned()
        .unwrap_or_else(|| error.to_string().into())
}

/// What the decoder failed on, keeping the texts that are ours translatable.
pub(crate) fn decode_reason(error: &Error) -> Reason {
    match error {
        Error::IoError(e) => io_reason(e),
        Error::Unsupported(dec::NO_AUDIO_TRACK) => Reason::NoAudioTrack,
        Error::Unsupported(dec::NO_AUDIO_PARAMETERS) => Reason::NoAudioParameters,
        other => other.to_string().into(),
    }
}

/// The engine's handle on a deck thread. Dropping it cancels the thread.
pub(crate) struct Deck {
    pub(crate) msgs: Receiver<Msg>,
    seeks: Sender<(u32, Duration)>,
    seeking: Arc<Seeking>,
    cancel: Arc<AtomicBool>,
}

impl Deck {
    /// Starts loading `track` at `start`, converting to the given device format.
    pub(crate) fn spawn(
        http: &Http,
        track: &Track,
        rate: u32,
        channels: usize,
        start: Duration,
    ) -> Self {
        let (msg_tx, msgs) = sync_channel(AHEAD);
        let (seeks, seek_rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let seeking = Arc::new(Seeking::default());
        let worker = Worker {
            msgs: msg_tx,
            seeks: seek_rx,
            seeking: seeking.clone(),
            cancel: cancel.clone(),
            rate,
            channels,
        };
        let (http, track) = (http.clone(), track.clone());
        if !start.is_zero() {
            let _ = seeks.send((0, start));
        }
        // If the thread cannot start, `msgs` disconnects and the engine reports it.
        let _ = thread::Builder::new()
            .name("acli-decode".into())
            .spawn(move || {
                if let Err(e) = worker.run(http, &track) {
                    worker.send_last(Msg::Failed(e));
                }
            });
        Self {
            msgs,
            seeks,
            seeking,
            cancel,
        }
    }

    /// Jumps within the track; audio that follows carries `epoch`.
    pub(crate) fn seek(&self, epoch: u32, to: Duration) {
        // Before sending, so the worker never takes a seek nobody asked for.
        self.seeking.asked.store(epoch, SeqCst);
        let _ = self.seeks.send((epoch, to));
    }
}

impl Drop for Deck {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

struct Worker {
    msgs: SyncSender<Msg>,
    seeks: Receiver<(u32, Duration)>,
    seeking: Arc<Seeking>,
    cancel: Arc<AtomicBool>,
    rate: u32,
    channels: usize,
}

impl Worker {
    fn send_last(&self, mut msg: Msg) {
        while !self.cancel.load(Relaxed) {
            match self.msgs.try_send(msg) {
                Err(TrySendError::Full(m)) => msg = m,
                _ => return,
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn run(&self, http: Http, track: &Track) -> Result<(), Reason> {
        let link = Link {
            http: http.clone(),
            cancel: self.cancel.clone(),
            seeking: self.seeking.clone(),
        };
        let resume = track.transcode.is_none();
        let (mut source, mime) =
            Source::open(http, track.url.clone(), self.cancel.clone(), resume, None)
                .map_err(|e| io_reason(&e))?;
        source.interrupt_on(self.seeking.clone());
        let progress = source.progress();
        self.send_last(Msg::Tap(source.tap()));
        let fail = |e: Error| Reason::CannotDecode(Box::new(decode_reason(&e)));
        let mut dec = Dec::open(Box::new(source), &mime, track.suffix.as_deref()).map_err(fail)?;
        self.seeking.armed.store(true, SeqCst);
        let mut transcoded = track.transcode.map(|transcode| {
            Transcoded::new(link, track, transcode, &dec, progress.rewound_progress())
        });
        let duration = match &transcoded {
            Some(t) => t.duration,
            None => dec.duration_secs(),
        };
        self.send_last(Msg::Gain(dec.replay_gain()));
        if let Some(d) = duration {
            self.send_last(Msg::Duration(Duration::from_secs_f64(d)));
        }
        let (mut pcm, mut tmp) = (Vec::new(), Vec::new());
        let mut convert: Option<Convert> = None;
        let mut epoch = 0;
        let mut pending: Option<Msg> = None;
        let mut ended = false;
        while !self.cancel.load(Relaxed) {
            match self.seeks.try_recv() {
                Ok(mut latest) => {
                    // Of several in a row only the last is worth a request.
                    while let Ok(later) = self.seeks.try_recv() {
                        latest = later;
                    }
                    let (new_epoch, to) = latest;
                    epoch = new_epoch;
                    self.seeking.taken.store(epoch, SeqCst);
                    pending = None;
                    convert = None;
                    ended = false;
                    let mut secs = to.as_secs_f64();
                    if let Some(d) = duration {
                        secs = secs.min(d);
                    }
                    if let Some(t) = &mut transcoded {
                        match t.open_at(secs) {
                            Ok(Some((again, tap))) => {
                                dec = again;
                                if let Some(tap) = tap {
                                    self.send_last(Msg::Tap(tap));
                                }
                            }
                            Ok(None) => {
                                ended = true;
                                pending = Some(Msg::End(epoch));
                            }
                            // A newer seek cuts this one short.
                            Err(_) if self.seeking.pending() => {}
                            Err(e) => return Err(e),
                        }
                    } else {
                        self.seek_original(&mut dec, &progress, &mime, track, duration, secs)
                            .map(|past| {
                                if past {
                                    ended = true;
                                    pending = Some(Msg::End(epoch));
                                }
                            })?;
                    }
                }
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => {}
            }
            if let Some(msg) = pending.take() {
                match self.msgs.try_send(msg) {
                    Ok(()) => {}
                    Err(TrySendError::Full(m)) => {
                        pending = Some(m);
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(TrySendError::Disconnected(_)) => break,
                }
            } else if ended {
                thread::sleep(Duration::from_millis(20));
            } else {
                let more = dec.next(&mut pcm, &mut tmp);
                // Whatever came out belongs before the seek, even an error.
                if self.seeking.pending() {
                    continue;
                }
                // A transcoded stream that was cut off is opened again where it
                // stopped; the converter goes on, so nothing is heard twice.
                if let Some(t) = &mut transcoded
                    && !matches!(more, Ok(true))
                    && let Some(why) = t.failure()
                {
                    match t.recover(dec.rate, why) {
                        Ok(Some((again, tap))) => {
                            dec = again;
                            if let Some(tap) = tap {
                                self.send_last(Msg::Tap(tap));
                            }
                            continue;
                        }
                        Ok(None) => {}
                        Err(_) if self.seeking.pending() => continue,
                        Err(e) => return Err(e),
                    }
                }
                let cut = transcoded.as_ref().is_some_and(|t| t.failure().is_some());
                // Past the recovery, a cut stream means the track is over.
                let more = if cut && !matches!(more, Ok(true)) {
                    false
                } else {
                    more.map_err(fail)?
                };
                if let Some(t) = &mut transcoded {
                    t.heard(pcm.len() / dec.channels.max(1));
                }
                let mut out = Vec::new();
                if more {
                    if pcm.is_empty() {
                        continue;
                    }
                    let source = (dec.rate, dec.channels);
                    if convert.as_ref().is_none_or(|c| c.source != source) {
                        convert = Some(Convert::new(source, self.rate, self.channels)?);
                    }
                    if let Some(c) = &mut convert {
                        c.push(&pcm, &mut out)?;
                    }
                    if !out.is_empty() {
                        pending = Some(Msg::Pcm(epoch, out));
                    }
                } else {
                    if let Some(c) = &mut convert {
                        c.finish(&mut out)?;
                    }
                    if !out.is_empty() {
                        self.send_last(Msg::Pcm(epoch, out));
                    }
                    ended = true;
                    pending = Some(Msg::End(epoch));
                }
            }
        }
        Ok(())
    }

    /// Seeks within the file the server holds. Whether `secs` turned out to be
    /// past its end.
    fn seek_original(
        &self,
        dec: &mut Dec,
        progress: &Progress,
        mime: &str,
        track: &Track,
        duration: Option<f64>,
        secs: f64,
    ) -> Result<bool, Reason> {
        // Accurate MP3 seek reads every byte up to the target: only when local.
        let local =
            duration.is_some_and(|d| progress.local_fraction() >= (secs / d + 0.05).min(1.0));
        let mode = if dec.mp3 && !local {
            SeekMode::Coarse
        } else {
            SeekMode::Accurate
        };
        let mut sought = dec.seek(secs, mode);
        // A stream opened before its length was known cannot go back,
        // even once it is all here: open it again and read forward.
        if matches!(
            sought,
            Err(Error::SeekError(
                SeekErrorKind::Unseekable | SeekErrorKind::ForwardOnly
            ))
        ) {
            let again = progress.rewound(self.seeking.clone());
            let suffix = track.suffix.as_deref();
            if let Ok(again) = Dec::open(Box::new(again), mime, suffix) {
                *dec = again;
                sought = dec.seek(secs, SeekMode::Accurate);
            }
        }
        // A newer seek cuts this one short; that is not a failure.
        if sought.is_err() && !self.seeking.pending() {
            // Past the last packet: treat it as the end of the track.
            if duration.is_some_and(|d| secs >= d - 0.5) {
                return Ok(true);
            }
            return Err(Reason::CannotSeek);
        }
        Ok(false)
    }
}
