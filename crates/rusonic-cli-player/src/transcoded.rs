//! Seeking in a stream the server transcodes as it sends it: there is no byte
//! to ask for, so it is opened again at a time, or read forward up to it.
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rusonic_cli_domain::{Reason, SecretUrl, Track, Transcode};

use crate::dec::Dec;
use crate::http::{Http, Progress, Seeking, Source};

/// Reopenings in a row that may yield no audio before giving up.
const FRUITLESS: u8 = 3;
/// A stream lost this close to the end has played what matters.
const TAIL_SECS: f64 = 1.0;

/// What `open_at` and the first opening need from the deck.
#[derive(Clone)]
pub(crate) struct Link {
    pub(crate) http: Http,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) seeking: Arc<Seeking>,
}

/// A decoder reading a new response.
pub(crate) struct Opened {
    pub(crate) dec: Dec,
    pub(crate) progress: Progress,
    source_tap: crate::http::Tap,
}

impl Link {
    /// Requests `url` and probes what comes back.
    fn open(
        &self,
        url: SecretUrl,
        suffix: Option<&str>,
        resume: bool,
        fail: fn(Reason) -> Reason,
    ) -> Result<Opened, Reason> {
        let (mut source, mime) = Source::open(
            self.http.clone(),
            url,
            self.cancel.clone(),
            resume,
            Some(&self.seeking),
        )
        .map_err(|e| crate::deck::io_reason(&e))?;
        source.interrupt_on(self.seeking.clone());
        let progress = source.progress();
        let source_tap = source.tap();
        let dec = Dec::open(Box::new(source), &mime, suffix)
            .map_err(|e| fail(crate::deck::decode_reason(&e)))?;
        Ok(Opened {
            dec,
            progress,
            source_tap,
        })
    }
}

/// Where a transcoded track is being read from.
pub(crate) struct Transcoded {
    link: Link,
    url: SecretUrl,
    suffix: Option<String>,
    transcode: Transcode,
    /// Length from the library: a stream cannot tell, or tells only its own.
    pub(crate) duration: Option<f64>,
    /// The stream from the start, kept downloading for the waveform and for
    /// seeks that need no new request.
    whole: Progress,
    _keep: Source,
    /// What the decoder reads.
    playing: Progress,
    /// Time of the first frame of the decoder, and frames it has given since.
    from: f64,
    frames: u64,
    fruitless: u8,
}

/// A decoder to go on with, and the new download for the waveform, if any.
pub(crate) type Reopened = (Dec, Option<crate::http::Tap>);

impl Transcoded {
    /// Takes over the download just opened from the start of `track`.
    pub(crate) fn new(
        link: Link,
        track: &Track,
        mut transcode: Transcode,
        dec: &Dec,
        whole: Progress,
    ) -> Self {
        // The server sent something else, so it would ignore an offset too.
        if dec.format() != Some(transcode.format) {
            transcode.offset_param = None;
        }
        Self {
            url: track.url.clone(),
            suffix: track.suffix.clone(),
            transcode,
            duration: track.duration.map(|d| d.as_secs_f64()),
            _keep: whole.rewound(link.seeking.clone()),
            playing: whole.rewound_progress(),
            whole,
            link,
            from: 0.0,
            frames: 0,
            fruitless: 0,
        }
    }

    /// Counts what the decoder gave.
    pub(crate) fn heard(&mut self, frames: usize) {
        self.frames += frames as u64;
    }

    /// Why what is being read was cut off, if it was.
    pub(crate) fn failure(&self) -> Option<Reason> {
        self.playing.failure()
    }

    fn near_end(&self, secs: f64, margin: f64) -> bool {
        self.duration.is_some_and(|d| secs >= d - margin)
    }

    /// Goes on from where a cut stream stopped. `None` when so little was left
    /// that the track is over.
    pub(crate) fn recover(&mut self, rate: u32, why: Reason) -> Result<Option<Reopened>, Reason> {
        let secs = self.from + self.frames as f64 / f64::from(rate.max(1));
        if self.near_end(secs, TAIL_SECS) {
            return Ok(None);
        }
        self.fruitless = if self.frames == 0 {
            self.fruitless + 1
        } else {
            0
        };
        if self.fruitless >= FRUITLESS {
            return Err(why);
        }
        self.open_at(secs)
    }

    /// A decoder whose next audio is at `secs`, exactly. `None` when there is
    /// nothing from there on.
    pub(crate) fn open_at(&mut self, secs: f64) -> Result<Option<Reopened>, Reason> {
        self.from = secs;
        self.frames = 0;
        let fail: fn(Reason) -> Reason = |e| Reason::CannotDecode(Box::new(e));
        // All of it on disk beats asking the server again.
        if !self.whole.complete()
            && let Some(param) = self.transcode.offset_param
            && secs >= 1.0
        {
            let start = secs.floor();
            let url = SecretUrl::new(format!("{}&{param}={start}", self.url.expose()));
            match self.link.open(url, self.suffix.as_deref(), false, fail) {
                Ok(mut opened) if opened.dec.format() == Some(self.transcode.format) => {
                    opened.dec.skip_to(secs - start);
                    self.playing = opened.progress;
                    return Ok(Some((opened.dec, None)));
                }
                // Not what was asked for: the offset cannot be trusted.
                Ok(_) => self.transcode.offset_param = None,
                Err(_) if self.near_end(secs, 1.0) && !self.link.seeking.pending() => {
                    return Ok(None);
                }
                Err(e) => return Err(e),
            }
        }
        let mut tap = None;
        let mut dec = if self.whole.failure().is_some() && !self.whole.complete() {
            let opened = self
                .link
                .open(self.url.clone(), self.suffix.as_deref(), false, fail)?;
            self._keep = opened.progress.rewound(self.link.seeking.clone());
            self.whole = opened.progress;
            self.playing = self.whole.rewound_progress();
            tap = Some(opened.source_tap);
            opened.dec
        } else {
            let source = self.whole.rewound(self.link.seeking.clone());
            self.playing = self.whole.rewound_progress();
            let mime = self.whole.mime();
            Dec::open(Box::new(source), &mime, self.suffix.as_deref())
                .map_err(|e| fail(crate::deck::decode_reason(&e)))?
        };
        dec.skip_to(secs);
        Ok(Some((dec, tap)))
    }
}
