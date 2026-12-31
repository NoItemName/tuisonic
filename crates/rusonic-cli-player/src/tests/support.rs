//! Fake output, scripted server and helpers shared by the tests.
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rusonic_cli_domain::{PlayState, Player, PlayerEvent, Reason, SecretUrl, Track};

use crate::output::{Backend, Controls, Output, Renderer, wire};
use crate::{NativePlayer, Tuning};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits for `done`, failing the test after a generous deadline.
pub(super) fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Short time limits; patient enough that a loaded machine does not trip them.
pub(super) fn tuning() -> Tuning {
    Tuning {
        connect: Duration::from_secs(2),
        stall: Duration::from_secs(5),
        patience: Duration::from_secs(5),
        backoff: Duration::from_millis(2),
        backoff_max: Duration::from_millis(10),
        silence: Duration::from_secs(10),
        wave_every: Duration::ZERO,
        ..Tuning::default()
    }
}

/// Makes the small fixtures behave like real songs: the end of the file, which
/// the format probe reads first, is fetched with its own range request, and a
/// request blocked behind a wall notices quickly.
pub(super) fn ranged() -> Tuning {
    Tuning {
        skip: 512,
        stall: Duration::from_millis(100),
        patience: Duration::from_secs(60),
        ..tuning()
    }
}

/// Bytes at the end of a file that a wall lets through.
const TAIL: usize = 1000;

#[derive(Default)]
pub(super) struct DeviceState {
    renderer: Option<Renderer>,
    dead: Option<Arc<AtomicBool>>,
    controls: Option<Arc<Controls>>,
    pub(super) rate: u32,
    pub(super) channels: usize,
    /// Successful openings so far.
    pub(super) opens: usize,
    /// How many of the next openings fail.
    pub(super) fail_opens: usize,
    /// Callbacks have silently stopped.
    pub(super) stalled: bool,
}

/// A sound card that only plays when a test pulls from it.
#[derive(Clone, Default)]
pub(super) struct Device {
    state: Arc<Mutex<DeviceState>>,
    /// Streams not yet dropped.
    pub(super) streams: Arc<AtomicUsize>,
}

struct Stream(Arc<AtomicUsize>);

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Backend for Device {
    fn open(&self, controls: &Arc<Controls>) -> Result<Output, Reason> {
        let mut d = self.lock();
        if d.fail_opens > 0 {
            d.fail_opens -= 1;
            return Err("no such device".into());
        }
        let (ring, renderer) = wire(controls, d.rate, d.channels);
        let dead = Arc::new(AtomicBool::new(false));
        d.renderer = Some(renderer);
        d.dead = Some(dead.clone());
        d.controls = Some(controls.clone());
        d.opens += 1;
        d.stalled = false;
        self.streams.fetch_add(1, Ordering::SeqCst);
        Ok(Output {
            ring,
            rate: d.rate,
            channels: d.channels,
            dead,
            _stream: Box::new(Stream(self.streams.clone())),
        })
    }
}

impl Device {
    pub(super) fn new(rate: u32, channels: usize) -> Self {
        let device = Self::default();
        {
            let mut d = device.lock();
            d.rate = rate;
            d.channels = channels;
        }
        device
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, DeviceState> {
        lock(&self.state)
    }

    /// The stream reports an error.
    pub(super) fn break_stream(&self) {
        if let Some(dead) = &self.lock().dead {
            dead.store(true, Ordering::SeqCst);
        }
    }

    /// Frames waiting in the ring.
    pub(super) fn queued(&self) -> usize {
        let d = self.lock();
        d.renderer
            .as_ref()
            .map_or(0, |r| r.ring.slots() / d.channels)
    }

    /// One callback of at most `frames`, never more than what is queued, so the
    /// result has no silence made up by underruns. Empty while paused.
    pub(super) fn pull(&self, frames: usize) -> Vec<f32> {
        let mut d = self.lock();
        if d.stalled {
            return Vec::new();
        }
        let channels = d.channels;
        let paused = d
            .controls
            .as_ref()
            .is_some_and(|c| c.paused.load(Ordering::SeqCst));
        let Some(r) = &mut d.renderer else {
            return Vec::new();
        };
        r.render::<f32>(&mut []);
        if paused {
            return Vec::new();
        }
        let mut out = vec![0.0; frames.min(r.ring.slots() / channels) * channels];
        r.render(&mut out);
        out
    }

    /// Lets the gain ramp settle while the ring is still empty.
    fn warm_up(&self) {
        let mut d = self.lock();
        let mut silence = vec![0.0f32; d.channels * d.rate as usize / 50];
        if let Some(r) = &mut d.renderer {
            r.render(&mut silence);
        }
    }
}

/// A player on a fake device, with everything heard and reported so far.
pub(super) struct Rig {
    pub(super) player: NativePlayer,
    pub(super) events: Receiver<PlayerEvent>,
    pub(super) device: Device,
    pub(super) heard: Vec<f32>,
    log: Vec<String>,
    failures: Vec<String>,
}

impl Rig {
    pub(super) fn new(rate: u32, channels: usize) -> Self {
        Self::with(rate, channels, tuning())
    }

    pub(super) fn with(rate: u32, channels: usize, tuning: Tuning) -> Self {
        let device = Device::new(rate, channels);
        let (player, events) =
            NativePlayer::start(Box::new(device.clone()), tuning).expect("fake device");
        player.set_volume(1.0);
        device.warm_up();
        Self {
            player,
            events,
            device,
            heard: Vec::new(),
            log: Vec::new(),
            failures: Vec::new(),
        }
    }

    /// Events so far, as `Started(1)`, `Finished(1)` or `Failed(1)`.
    pub(super) fn log(&mut self) -> Vec<String> {
        for event in self.events.try_iter() {
            self.log.push(match event {
                PlayerEvent::Started(t) => format!("Started({t})"),
                PlayerEvent::Finished(t) => format!("Finished({t})"),
                PlayerEvent::Failed(t, message) => {
                    self.failures.push(message.to_string());
                    format!("Failed({t})")
                }
            });
        }
        self.log.clone()
    }

    /// Waits for `count` events while the callbacks run without playing anything.
    pub(super) fn wait_events(&mut self, count: usize) {
        wait_for("events", || {
            self.device.pull(0);
            self.log().len() >= count
        });
    }

    /// Messages of the failures so far; none may leak the signed URL.
    pub(super) fn failures(&mut self) -> Vec<String> {
        self.log();
        for m in &self.failures {
            assert!(
                !m.contains("127.0.0.1") && !m.contains("sesame") && !m.contains("http://"),
                "URL in {m:?}"
            );
        }
        self.failures.clone()
    }

    /// Plays on until `done`.
    pub(super) fn run_until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:?}, heard {}, {:?} {:?}",
                self.player.status(),
                self.heard.len(),
                self.log(),
                self.failures,
            );
            let chunk = self.device.pull(256);
            self.heard.extend(chunk);
            thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn until_event(&mut self, event: &str) {
        self.run_until(event, |r| r.log().iter().any(|e| e == event));
    }

    /// Plays until `frames` frames have been heard in all.
    pub(super) fn until_heard(&mut self, frames: usize) {
        let channels = self.device.lock().channels;
        // Not `run_until`, which pulls on its own and would overshoot.
        wait_for("audio", || {
            while self.heard.len() < frames * channels {
                let want = (frames - self.heard.len() / channels).min(256);
                let chunk = self.device.pull(want);
                if chunk.is_empty() {
                    return false;
                }
                self.heard.extend(chunk);
            }
            true
        });
    }

    /// Waits, without playing anything, for the ring to hold `frames`.
    pub(super) fn until_queued(&self, frames: usize) {
        wait_for("queued audio", || self.device.queued() >= frames);
    }

    /// Times queued audio has been discarded.
    pub(super) fn flushes(&self) -> u64 {
        self.player.controls.flush.load(Ordering::SeqCst)
    }

    pub(super) fn until_state(&mut self, state: PlayState) {
        self.run_until("state", |r| r.player.status().state == state);
    }

    /// Seeks while paused and waits for it to be applied.
    pub(super) fn seek_paused(&mut self, to: Duration) {
        self.player.pause();
        let before = self.flushes();
        self.player.seek(to);
        wait_for("seek", || {
            // The fake callback must run for the flush to be carried out.
            self.device.pull(0);
            self.flushes() > before && self.player.status().position == to
        });
    }
}

/// What the server does with one request instead of serving it properly.
#[derive(Clone)]
pub(super) enum Fault {
    /// Announces everything, sends this many body bytes and hangs up.
    Drop(usize),
    /// Sends this many body bytes and waits for `release`.
    Stall(usize),
    /// The same from a transcoder that announces the length beforehand.
    SizedStall(usize),
    /// Hangs up without answering.
    Refuse,
    Status(u16),
    /// The same, once `release` is called.
    LateStatus(u16),
    /// HTTP 200 with a document instead of audio.
    Document(&'static str, &'static str),
    IgnoreRange,
    /// Claims the file is this much longer than before.
    Grown(usize),
    /// Answers a range request from the wrong offset.
    WrongRange,
    NoLength,
    NoLengthStall(usize),
}

#[derive(Default)]
struct Served {
    files: HashMap<String, Vec<u8>>,
    plan: Mutex<HashMap<String, VecDeque<Fault>>>,
    /// Name and range start of every request.
    requests: Mutex<Vec<(String, Option<usize>)>>,
    down: AtomicBool,
    /// Name and offset from which nothing but the tail is sent until released.
    wall: Mutex<Option<(String, usize)>>,
    released: AtomicBool,
    stop: AtomicBool,
    /// Answer as a transcoder does: chunked, of unknown length, whole.
    live: AtomicBool,
}

/// A minimal HTTP/1.1 server with Range support and scripted faults.
pub(super) struct Server {
    addr: SocketAddr,
    served: Arc<Served>,
}

pub(super) fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Samples of a 16 bit WAV fixture, read independently of the decoder.
pub(super) fn wav_samples(name: &str) -> Vec<f32> {
    let bytes = fixture(name);
    let at = bytes
        .windows(4)
        .position(|w| w == b"data")
        .expect("data chunk");
    bytes[at + 8..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| f32::from(i16::from_le_bytes(b)) / 32768.0)
        .collect()
}

const FIXTURES: [&str; 12] = [
    "mono.wav",
    "mono.flac",
    "second.wav",
    "second.flac",
    "stereo.wav",
    "stereo.flac",
    "rate11k.wav",
    "rate11k.flac",
    "tone.mp3",
    "tone.ogg",
    "tone.opus",
    "tone.m4a",
];

impl Server {
    pub(super) fn new() -> Self {
        Self::with_files(Vec::new())
    }

    /// Serves the fixtures and `extra` files.
    pub(super) fn with_files(extra: Vec<(&str, Vec<u8>)>) -> Self {
        let mut files: HashMap<String, Vec<u8>> = FIXTURES
            .iter()
            .map(|n| (n.to_string(), fixture(n)))
            .collect();
        files.extend(extra.into_iter().map(|(n, b)| (n.to_string(), b)));
        let served = Arc::new(Served {
            files,
            ..Served::default()
        });
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("address");
        let s = served.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if s.stop.load(Ordering::SeqCst) {
                    return;
                }
                let s = s.clone();
                thread::spawn(move || respond(&s, stream));
            }
        });
        Self { addr, served }
    }

    pub(super) fn url(&self, name: &str) -> SecretUrl {
        SecretUrl::new(format!("http://{}/{name}?t=sesame", self.addr))
    }

    pub(super) fn track(&self, token: u64, name: &str) -> Track {
        Track {
            token,
            url: self.url(name),
            suffix: name.rsplit_once('.').map(|(_, e)| e.to_owned()),
            transcode: None,
            duration: None,
            replay_gain: Default::default(),
        }
    }

    /// Serves every file as a transcoder sends its output.
    pub(super) fn go_live(&self) {
        self.served.live.store(true, Ordering::SeqCst);
    }

    /// The faults for the next requests of `name`, one each.
    pub(super) fn script(&self, name: &str, faults: impl IntoIterator<Item = Fault>) {
        lock(&self.served.plan)
            .entry(name.to_owned())
            .or_default()
            .extend(faults);
    }

    /// Every connection is closed unanswered while down.
    pub(super) fn set_down(&self, down: bool) {
        self.served.down.store(down, Ordering::SeqCst);
    }

    /// The network dies at byte `at` of `name`, sparing the end of the file.
    pub(super) fn wall(&self, name: &str, at: usize) {
        *lock(&self.served.wall) = Some((name.to_owned(), at));
    }

    /// Lets stalled responses and walls go.
    pub(super) fn release(&self) {
        self.served.released.store(true, Ordering::SeqCst);
    }

    /// Range starts of the requests made for `name`, including refused ones.
    pub(super) fn requests(&self, name: &str) -> Vec<Option<usize>> {
        lock(&self.served.requests)
            .iter()
            .filter(|r| r.0 == name)
            .map(|r| r.1)
            .collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.served.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

fn respond(served: &Served, mut stream: TcpStream) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let (mut name, mut range) = (String::new(), None);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if let Some(path) = line.strip_prefix("GET /") {
            name = path.split(['?', ' ']).next().unwrap_or("").to_owned();
            // A request with an offset is another file, `name@seconds`.
            if let Some((_, at)) = path.split_once("offsetSeconds=") {
                let at = at.split(['&', ' ']).next().unwrap_or("");
                name = format!("{name}@{at}");
            }
        }
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("range: bytes=") {
            range = v.trim().trim_end_matches('-').parse::<usize>().ok();
        }
        if line == "\r\n" {
            break;
        }
    }
    lock(&served.requests).push((name.clone(), range));
    if served.down.load(Ordering::SeqCst) {
        return;
    }
    let fault = lock(&served.plan)
        .get_mut(&name)
        .and_then(VecDeque::pop_front);
    let Some(body) = served.files.get(&name) else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let file = name.split('@').next().unwrap_or_default();
    let mime = match file.rsplit_once('.').map(|(_, e)| e) {
        Some("wav") => "audio/wav",
        Some("flac") => "audio/flac",
        Some("mp3") => "audio/mpeg",
        Some("ogg" | "opus") => "audio/ogg",
        Some("m4a") => "audio/mp4",
        _ => "application/octet-stream",
    };
    match fault {
        Some(Fault::Refuse) => return,
        Some(Fault::Status(code) | Fault::LateStatus(code)) => {
            if matches!(fault, Some(Fault::LateStatus(_))) {
                while !served.released.load(Ordering::SeqCst) && !served.stop.load(Ordering::SeqCst)
                {
                    thread::sleep(Duration::from_millis(2));
                }
            }
            let head =
                format!("HTTP/1.1 {code} No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            return;
        }
        Some(Fault::Document(kind, text)) => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
            let _ = stream.write_all(head.as_bytes());
            return;
        }
        _ => {}
    }
    let sized = matches!(fault, Some(Fault::SizedStall(_)));
    if served.live.load(Ordering::SeqCst) && !sized {
        respond_live(served, stream, mime, body, fault);
        return;
    }
    let no_length = matches!(fault, Some(Fault::NoLength | Fault::NoLengthStall(_)));
    let start = match (&fault, range) {
        (Some(Fault::IgnoreRange), _) => None,
        _ if no_length => None,
        (_, r) => r.filter(|&r| r < body.len()),
    };
    let grown = match fault {
        Some(Fault::Grown(n)) => n,
        _ => 0,
    };
    let total = body.len() + grown;
    let from = start.unwrap_or(0);
    let mut head = match start {
        Some(a) => {
            let claimed = match fault {
                Some(Fault::WrongRange) => a + 1,
                _ => a,
            };
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {claimed}-{}/{total}\r\n",
                total - 1
            )
        }
        None => "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\n".to_owned(),
    };
    head += &format!("Content-Type: {mime}\r\nConnection: close\r\n");
    if !no_length {
        head += &format!("Content-Length: {}\r\n", total - from);
    }
    head += "\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    let rest = &body[from..];
    let wall = lock(&served.wall)
        .as_ref()
        .filter(|w| w.0 == name && from + TAIL < body.len())
        .map(|w| w.1.saturating_sub(from));
    let stall = match fault {
        Some(Fault::Drop(n)) => {
            let _ = stream.write_all(&rest[..n.min(rest.len())]);
            return;
        }
        Some(Fault::Stall(n) | Fault::NoLengthStall(n) | Fault::SizedStall(n)) => Some(n),
        _ => wall,
    };
    let Some(n) = stall.map(|n| n.min(rest.len())) else {
        let _ = stream.write_all(rest);
        return;
    };
    if stream.write_all(&rest[..n]).is_err() {
        return;
    }
    while !served.released.load(Ordering::SeqCst) {
        if served.stop.load(Ordering::SeqCst) {
            return;
        }
        thread::sleep(Duration::from_millis(2));
    }
    let _ = stream.write_all(&rest[n..]);
}

fn respond_live(
    served: &Served,
    mut stream: TcpStream,
    mime: &str,
    body: &[u8],
    fault: Option<Fault>,
) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nTransfer-Encoding: chunked\r\n\
         Connection: close\r\n\r\n"
    );
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    let chunk = |stream: &mut TcpStream, bytes: &[u8]| {
        bytes.is_empty()
            || write!(stream, "{:x}\r\n", bytes.len())
                .and_then(|()| stream.write_all(bytes))
                .and_then(|()| stream.write_all(b"\r\n"))
                .is_ok()
    };
    let (first, then_stall) = match fault {
        Some(Fault::Drop(n)) => {
            chunk(&mut stream, &body[..n.min(body.len())]);
            return;
        }
        Some(Fault::Stall(n)) => (n.min(body.len()), true),
        _ => (body.len(), false),
    };
    if !chunk(&mut stream, &body[..first]) {
        return;
    }
    while then_stall && !served.released.load(Ordering::SeqCst) {
        if served.stop.load(Ordering::SeqCst) {
            return;
        }
        thread::sleep(Duration::from_millis(2));
    }
    if chunk(&mut stream, &body[first..]) {
        let _ = stream.write_all(b"0\r\n\r\n");
    }
}

/// Root mean square of the difference.
pub(super) fn rms_error(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    (a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>() / a.len().max(1) as f32).sqrt()
}

/// The ideal 0.5 amplitude tone of the lossy fixtures.
pub(super) fn sine(freq: f64, rate: u32, from: usize, len: usize) -> Vec<f32> {
    (from..from + len)
        .map(|i| (0.5 * (std::f64::consts::TAU * freq * i as f64 / f64::from(rate)).sin()) as f32)
        .collect()
}

/// Frequency from the spacing of the rising zero crossings.
pub(super) fn frequency(mono: &[f32], rate: u32) -> f64 {
    let crossings: Vec<f64> = mono
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + f64::from(-w[0] / (w[1] - w[0])))
        .collect();
    let (first, last) = (crossings[0], crossings[crossings.len() - 1]);
    (crossings.len() - 1) as f64 * f64::from(rate) / (last - first)
}

/// One channel of interleaved audio.
pub(super) fn channel(samples: &[f32], channels: usize, which: usize) -> Vec<f32> {
    samples.chunks_exact(channels).map(|f| f[which]).collect()
}
