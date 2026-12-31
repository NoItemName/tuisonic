//! Progressive download into an anonymous temp file, readable while it fills.
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use reqwest::blocking::{Client, Response};
use reqwest::{StatusCode, header};
use rusonic_cli_domain::{Reason, SecretUrl};
use symphonia::core::io::MediaSource;

use crate::Tuning;

/// The HTTP client and how patient downloads are with it.
#[derive(Clone)]
pub(crate) struct Http {
    client: Client,
    tuning: Tuning,
}

impl Http {
    /// Builds the client. Must be called outside any async runtime.
    pub(crate) fn new(tuning: &Tuning) -> Result<Self, reqwest::Error> {
        // In the blocking client the timeout applies to each operation, not to the whole body.
        let client = Client::builder()
            .connect_timeout(tuning.connect)
            .timeout(tuning.stall)
            .build()?;
        Ok(Self {
            client,
            tuning: *tuning,
        })
    }
}

struct State {
    file: File,
    /// Filled byte ranges, sorted and disjoint.
    ranges: Vec<(u64, u64)>,
    len: Option<u64>,
    /// Content type of the first good response; `None` until the headers arrive.
    mime: Option<String>,
    ranges_ok: bool,
    /// Off for transcoded streams: their bytes cannot be asked for again, so a
    /// cut download fails for the deck to open the stream anew.
    resume: bool,
    /// Offset the downloader is writing at.
    at: u64,
    /// Offset the reader asks the downloader to jump to.
    want: Option<u64>,
    error: Option<Reason>,
}

impl State {
    fn filled_to(&self, pos: u64) -> Option<u64> {
        self.ranges
            .iter()
            .find(|r| r.0 <= pos && pos < r.1)
            .map(|r| r.1)
    }

    fn gap_from(&self, from: u64) -> u64 {
        self.filled_to(from).unwrap_or(from)
    }

    fn insert(&mut self, a: u64, b: u64) {
        self.ranges.push((a, b));
        self.ranges.sort_unstable();
        self.ranges.dedup_by(|next, prev| {
            let touches = next.0 <= prev.1;
            if touches {
                prev.1 = prev.1.max(next.1);
            }
            touches
        });
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    cancel: Arc<AtomicBool>,
    /// Playback readers alive; at none the download ends. Kept apart from
    /// `cancel`, which the deck still reads to decide whether to report its error.
    readers: AtomicUsize,
    /// See `Tuning::skip`.
    skip: u64,
}

/// Lets a seek interrupt a read that is waiting for the network.
#[derive(Default)]
pub(crate) struct Seeking {
    /// Off while the stream is being probed, which must not be interrupted.
    pub(crate) armed: AtomicBool,
    /// Epoch of the last seek asked for, and of the one being carried out.
    pub(crate) asked: AtomicU32,
    pub(crate) taken: AtomicU32,
}

impl Seeking {
    /// Whether a seek is waiting for the reader to give up what it is doing.
    pub(crate) fn pending(&self) -> bool {
        self.armed.load(SeqCst) && self.asked.load(SeqCst) != self.taken.load(SeqCst)
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, g: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait_timeout(g, Duration::from_millis(50))
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed) || self.readers.load(Relaxed) == 0
    }
}

fn cancelled_error() -> io::Error {
    io::Error::other("cancelled")
}

/// The reading side of a download.
pub(crate) struct Source {
    shared: Arc<Shared>,
    pos: u64,
    /// Set on a secondary reader: it never steers or cancels the download.
    passive: Option<Arc<AtomicBool>>,
    /// Set on the playback reader by its deck.
    seeking: Option<Arc<Seeking>>,
}

/// A handle from which secondary readers of a download are made.
#[derive(Clone)]
pub(crate) struct Tap(Arc<Shared>);

impl Tap {
    /// How many readers and threads still hold the download.
    #[cfg(test)]
    pub(crate) fn holders(&self) -> usize {
        Arc::strong_count(&self.0)
    }

    /// Whether the reader is waiting for the download to jump.
    #[cfg(test)]
    pub(crate) fn jumping(&self) -> bool {
        self.0.lock().want.is_some()
    }

    /// Whether both come from the same download.
    pub(crate) fn same(&self, other: &Tap) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// A reader from the start that waits for bytes until `stop` is set, and the content type.
    pub(crate) fn reader(&self, stop: Arc<AtomicBool>) -> (Source, String) {
        let mime = self.0.lock().mime.clone().unwrap_or_default();
        (
            Source {
                shared: self.0.clone(),
                pos: 0,
                passive: Some(stop),
                seeking: None,
            },
            mime,
        )
    }
}

/// A cheap view of how much of a download is local.
pub(crate) struct Progress(Arc<Shared>);

impl Progress {
    /// Whether every byte is here.
    pub(crate) fn complete(&self) -> bool {
        let s = self.0.lock();
        s.len.is_some_and(|len| s.filled_to(0).unwrap_or(0) >= len)
    }

    /// Why the download gave up, if it did.
    pub(crate) fn failure(&self) -> Option<Reason> {
        self.0.lock().error.clone()
    }

    /// Another view of the same download.
    pub(crate) fn rewound_progress(&self) -> Progress {
        Progress(self.0.clone())
    }

    /// Content type of the download.
    pub(crate) fn mime(&self) -> String {
        self.0.lock().mime.clone().unwrap_or_default()
    }

    /// Another playback reader, from the start.
    pub(crate) fn rewound(&self, seeking: Arc<Seeking>) -> Source {
        self.0.readers.fetch_add(1, Relaxed);
        Source {
            shared: self.0.clone(),
            pos: 0,
            passive: None,
            seeking: Some(seeking),
        }
    }

    /// Fraction of the file available contiguously from its start.
    pub(crate) fn local_fraction(&self) -> f64 {
        let s = self.0.lock();
        match s.len {
            Some(len) if len > 0 => s.filled_to(0).unwrap_or(0) as f64 / len as f64,
            _ => 0.0,
        }
    }
}

impl Source {
    /// Starts downloading and waits for the response headers, unless a seek
    /// pending in `interrupt` calls the wait off. `resume` says whether a cut
    /// download may go on from the byte it reached.
    pub(crate) fn open(
        http: Http,
        url: SecretUrl,
        cancel: Arc<AtomicBool>,
        resume: bool,
        interrupt: Option<&Seeking>,
    ) -> io::Result<(Self, String)> {
        let state = State {
            file: tempfile::tempfile()?,
            ranges: Vec::new(),
            len: None,
            mime: None,
            ranges_ok: false,
            resume,
            at: 0,
            want: None,
            error: None,
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            changed: Condvar::new(),
            cancel,
            readers: 1.into(),
            skip: http.tuning.skip,
        });
        let worker = shared.clone();
        thread::Builder::new()
            .name("rusonic-cli-download".into())
            .spawn(move || download(&worker, &http, &url))?;
        // Built before waiting: leaving early drops it, which ends the download.
        let source = Self {
            shared: shared.clone(),
            pos: 0,
            passive: None,
            seeking: None,
        };
        let mut s = shared.lock();
        let mime = loop {
            if shared.cancelled() || interrupt.is_some_and(Seeking::pending) {
                return Err(cancelled_error());
            }
            if let Some(m) = &s.mime {
                break m.clone();
            }
            if let Some(e) = &s.error {
                return Err(io::Error::other(e.clone()));
            }
            s = shared.wait(s);
        };
        drop(s);
        Ok((source, mime))
    }

    /// A handle for secondary readers.
    pub(crate) fn tap(&self) -> Tap {
        Tap(self.shared.clone())
    }

    /// Reads that would wait for data fail once a seek is pending.
    pub(crate) fn interrupt_on(&mut self, seeking: Arc<Seeking>) {
        self.seeking = Some(seeking);
    }

    /// A handle to query download progress after the source is given away.
    pub(crate) fn progress(&self) -> Progress {
        Progress(self.shared.clone())
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if self.passive.is_none() {
            self.shared.readers.fetch_sub(1, Relaxed);
        }
    }
}

impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut s = self.shared.lock();
        loop {
            let stopped = match &self.passive {
                Some(stop) => stop.load(Relaxed),
                None => self.shared.cancelled(),
            };
            if stopped {
                return Err(cancelled_error());
            }
            if s.len.is_some_and(|l| self.pos >= l) {
                return Ok(0);
            }
            if let Some(end) = s.filled_to(self.pos) {
                let n = buf.len().min((end - self.pos) as usize);
                s.file.seek(SeekFrom::Start(self.pos))?;
                let n = s.file.read(&mut buf[..n])?;
                self.pos += n as u64;
                return Ok(n);
            }
            if let Some(e) = &s.error {
                return Err(io::Error::other(e.clone()));
            }
            // A secondary reader can use what is left on disk, but nothing more will come.
            if self.shared.cancelled() {
                return Err(cancelled_error());
            }
            if self.seeking.as_ref().is_some_and(|k| k.pending()) {
                return Err(io::Error::other("interrupted by a seek"));
            }
            if self.passive.is_none()
                && s.ranges_ok
                && s.len.is_some()
                && (self.pos < s.at || self.pos - s.at > self.shared.skip)
            {
                s.want = Some(self.pos);
            }
            s = self.shared.wait(s);
        }
    }
}

impl Seek for Source {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let len = self.shared.lock().len;
        let target = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
            SeekFrom::End(d) => len.and_then(|l| l.checked_add_signed(d)),
        };
        self.pos = target.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

impl Source {
    /// The length to tell the decoder. Knowing it, a decoder may look at the
    /// end before playing, which in a transcoded stream means waiting for all
    /// of it; so there it is only told once everything is here.
    fn told_len(&self) -> Option<u64> {
        let s = self.shared.lock();
        let len = s.len?;
        (s.resume || s.filled_to(0).unwrap_or(0) >= len).then_some(len)
    }
}

impl MediaSource for Source {
    fn is_seekable(&self) -> bool {
        self.told_len().is_some()
    }
    fn byte_len(&self) -> Option<u64> {
        self.told_len()
    }
}

enum Stop {
    /// Worth retrying.
    Retry(Reason),
    Fatal(Reason),
    /// The requested stretch is done, or the reader wants another.
    Moved,
}

fn download(shared: &Shared, http: &Http, url: &SecretUrl) {
    let tuning = &http.tuning;
    let mut last_progress = Instant::now();
    let mut backoff = tuning.backoff;
    let mut at = 0;
    while !shared.cancelled() {
        {
            let mut s = shared.lock();
            if let Some(w) = s.want.take() {
                at = w;
            }
            at = s.gap_from(at);
            if let Some(len) = s.len {
                if at >= len {
                    at = s.gap_from(0);
                }
                if at >= len {
                    break;
                }
            }
            s.at = at;
        }
        let before = at;
        let result = fetch(shared, &http.client, url, &mut at);
        if at > before {
            last_progress = Instant::now();
            backoff = tuning.backoff;
        }
        match result {
            Ok(()) => break,
            Err(Stop::Moved) => {}
            Err(Stop::Fatal(e)) => {
                shared.lock().error = Some(e);
                break;
            }
            Err(Stop::Retry(e)) => {
                let cut = at > 0 && !shared.lock().resume;
                if cut || last_progress.elapsed() >= tuning.patience {
                    shared.lock().error = Some(e);
                    break;
                }
                let until = Instant::now() + backoff;
                while !shared.cancelled() {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    thread::sleep(left.min(Duration::from_millis(50)));
                }
                backoff = (backoff * 2).min(tuning.backoff_max);
            }
        }
        shared.changed.notify_all();
    }
    shared.changed.notify_all();
}

/// Never let the signed URL reach an error message.
fn redact(e: reqwest::Error) -> Reason {
    Reason::Network(e.without_url().to_string())
}

fn header_str(res: &Response, name: header::HeaderName) -> &str {
    res.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

/// The `message` attribute of a Subsonic error body, XML or JSON.
fn server_message(body: &str) -> Option<&str> {
    ["message=\"", "\"message\":\"", "\"message\" : \""]
        .iter()
        .find_map(|key| body.split_once(key)?.1.split('"').next())
}

/// One request, writing from `at` until the body ends or there is a reason to move.
fn fetch(shared: &Shared, client: &Client, url: &SecretUrl, at: &mut u64) -> Result<(), Stop> {
    let mut req = client.get(url.expose());
    if *at > 0 {
        req = req.header(header::RANGE, format!("bytes={at}-"));
    }
    let res = req.send().map_err(|e| Stop::Retry(redact(e)))?;
    let status = res.status();
    if !status.is_success() {
        let msg = Reason::StreamRefusedStatus(status.as_u16());
        return Err(if status.is_server_error() {
            Stop::Retry(msg)
        } else {
            Stop::Fatal(msg)
        });
    }
    let mime = header_str(&res, header::CONTENT_TYPE)
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime.starts_with("text/") || ["xml", "json", "html"].iter().any(|t| mime.ends_with(t)) {
        let mut body = Vec::new();
        let _ = res.take(4096).read_to_end(&mut body);
        let body = String::from_utf8_lossy(&body);
        let msg = server_message(&body).map_or(Reason::StreamRefused, |m| {
            Reason::StreamRefusedMessage(m.to_owned())
        });
        return Err(Stop::Fatal(msg));
    }
    let partial = status == StatusCode::PARTIAL_CONTENT;
    let (start, total) = if partial {
        let range = header_str(&res, header::CONTENT_RANGE)
            .strip_prefix("bytes ")
            .unwrap_or("");
        let start: Option<u64> = range.split('-').next().and_then(|v| v.parse().ok());
        if start != Some(*at) {
            return Err(Stop::Fatal(Reason::WrongByteRange));
        }
        (*at, range.rsplit('/').next().and_then(|v| v.parse().ok()))
    } else {
        (0, res.content_length())
    };
    let ignored = !partial && *at > 0;
    *at = start;
    {
        let mut s = shared.lock();
        // Splicing two different files would play garbage.
        if s.len.zip(total).is_some_and(|(known, now)| known != now) {
            return Err(Stop::Fatal(Reason::StreamChanged));
        }
        s.ranges_ok = s.resume
            && !ignored
            && (partial || header_str(&res, header::ACCEPT_RANGES).eq_ignore_ascii_case("bytes"));
        s.len = s.len.or(total);
        s.mime.get_or_insert(mime);
        s.at = *at;
    }
    shared.changed.notify_all();

    let mut res = res;
    let mut chunk = vec![0; 32 * 1024];
    loop {
        let n = res.read(&mut chunk);
        if shared.cancelled() {
            return Err(Stop::Moved);
        }
        let n = n.map_err(|_| Stop::Retry(Reason::DownloadInterrupted))?;
        let mut s = shared.lock();
        if n == 0 {
            return match s.len {
                None => {
                    s.len = Some(*at);
                    Ok(())
                }
                Some(len) if *at < len => Err(Stop::Retry(Reason::DownloadCutShort)),
                Some(_) => Err(Stop::Moved),
            };
        }
        s.file
            .seek(SeekFrom::Start(*at))
            .and_then(|_| s.file.write_all(&chunk[..n]))
            .map_err(|e| Stop::Fatal(Reason::CannotWriteTemp(e.to_string())))?;
        s.insert(*at, *at + n as u64);
        *at += n as u64;
        s.at = *at;
        // Reached data already on disk, or asked to jump: request again elsewhere.
        let moved = s.want.is_some() || (s.ranges_ok && s.filled_to(*at).is_some());
        drop(s);
        shared.changed.notify_all();
        if moved {
            return Err(Stop::Moved);
        }
    }
}
