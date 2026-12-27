//! One thread per loaded track: download, decode and convert.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{
    Receiver, Sender, SyncSender, TryRecvError, TrySendError, channel, sync_channel,
};
use std::thread;
use std::time::Duration;

use acli_domain::Track;
use reqwest::blocking::Client;
use symphonia::core::formats::SeekMode;

use crate::convert::Convert;
use crate::dec::Dec;
use crate::http::{Source, Tap};

/// Chunks decoded ahead of the output ring.
const AHEAD: usize = 4;

/// What a deck reports. Epochs tell stale audio from audio after the last seek.
pub(crate) enum Msg {
    Duration(Duration),
    /// Access to the download, for analysis.
    Tap(Tap),
    /// Interleaved samples in the device format.
    Pcm(u32, Vec<f32>),
    End(u32),
    Failed(String),
}

/// The engine's handle on a deck thread. Dropping it cancels the thread.
pub(crate) struct Deck {
    pub(crate) msgs: Receiver<Msg>,
    seeks: Sender<(u32, Duration)>,
    cancel: Arc<AtomicBool>,
}

impl Deck {
    /// Starts loading `track` at `start`, converting to the given device format.
    pub(crate) fn spawn(
        client: &Client,
        track: &Track,
        rate: u32,
        channels: usize,
        start: Duration,
    ) -> Self {
        let (msg_tx, msgs) = sync_channel(AHEAD);
        let (seeks, seek_rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            msgs: msg_tx,
            seeks: seek_rx,
            cancel: cancel.clone(),
            rate,
            channels,
        };
        let (client, track) = (client.clone(), track.clone());
        if !start.is_zero() {
            let _ = seeks.send((0, start));
        }
        // If the thread cannot start, `msgs` disconnects and the engine reports it.
        let _ = thread::Builder::new()
            .name("acli-decode".into())
            .spawn(move || {
                if let Err(e) = worker.run(client, &track) {
                    worker.send_last(Msg::Failed(e));
                }
            });
        Self {
            msgs,
            seeks,
            cancel,
        }
    }

    /// Jumps within the track; audio that follows carries `epoch`.
    pub(crate) fn seek(&self, epoch: u32, to: Duration) {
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

    fn run(&self, client: Client, track: &Track) -> Result<(), String> {
        let (source, mime) = Source::open(client, track.url.clone(), self.cancel.clone())
            .map_err(|e| e.to_string())?;
        let progress = source.progress();
        self.send_last(Msg::Tap(source.tap()));
        let fail = |e: symphonia::core::errors::Error| format!("cannot decode: {e}");
        let mut dec = Dec::open(Box::new(source), &mime, track.suffix.as_deref()).map_err(fail)?;
        let duration = dec.duration_secs();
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
                Ok((new_epoch, to)) => {
                    epoch = new_epoch;
                    pending = None;
                    convert = None;
                    ended = false;
                    let mut secs = to.as_secs_f64();
                    if let Some(d) = duration {
                        secs = secs.min(d);
                    }
                    // Accurate MP3 seek reads every byte up to the target: only when local.
                    let local = duration
                        .is_some_and(|d| progress.local_fraction() >= (secs / d + 0.05).min(1.0));
                    let mode = if dec.mp3 && !local {
                        SeekMode::Coarse
                    } else {
                        SeekMode::Accurate
                    };
                    if dec.seek(secs, mode).is_err() {
                        // Past the last packet: treat it as the end of the track.
                        if duration.is_some_and(|d| secs >= d - 0.5) {
                            ended = true;
                            pending = Some(Msg::End(epoch));
                        } else {
                            return Err("cannot seek in this stream".into());
                        }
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
                let more = dec.next(&mut pcm, &mut tmp).map_err(fail)?;
                let mut out = Vec::new();
                if more {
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
}
