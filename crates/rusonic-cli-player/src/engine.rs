//! The control thread: owns the output stream and feeds it from the decks.
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rusonic_cli_domain::{
    GainMode, PlayState, PlayerEvent, PlayerStatus, Reason, ReplayGain, Track,
};

use crate::Tuning;
use crate::deck::{Deck, Msg};
use crate::http::{Http, Tap};
use crate::output::{Backend, Controls, Output};
use crate::wave::{Shown, Waves};

/// What the engine thread is started with.
pub(crate) struct Setup {
    pub(crate) controls: Arc<Controls>,
    pub(crate) status: Arc<Mutex<PlayerStatus>>,
    pub(crate) ahead: Ahead,
    pub(crate) wave: Shown,
    pub(crate) events: Sender<PlayerEvent>,
    pub(crate) backend: Box<dyn Backend>,
    pub(crate) tuning: Tuning,
}

/// The last seek asked for, numbered, until the published status includes it.
/// Locked after the status when both are.
pub(crate) type Ahead = Arc<Mutex<Option<(u64, Duration)>>>;

pub(crate) enum Command {
    Play(Track),
    Prepare(Option<Track>),
    Stop,
    Seek(u64, Duration),
    ReplayGain(GainMode),
    Shutdown,
}

/// A loaded track and where its audio sits on the output timeline.
struct Slot {
    track: Track,
    deck: Deck,
    epoch: u32,
    /// Position of the first frame pushed since loading or seeking.
    base: Duration,
    /// Output frame at which that frame was pushed.
    start: Option<u64>,
    duration: Option<Duration>,
    /// ReplayGain figures of the file's tags.
    tags: ReplayGain,
    /// Access to the download, once it has started.
    tap: Option<Tap>,
    pending: Vec<f32>,
    offset: usize,
    /// Nothing more will come.
    ended: bool,
    /// The deck is gone; never reported as finished.
    failed: bool,
    announced: bool,
}

struct Engine {
    http: Http,
    backend: Box<dyn Backend>,
    tuning: Tuning,
    controls: Arc<Controls>,
    status: Arc<Mutex<PlayerStatus>>,
    ahead: Ahead,
    /// Number of the last seek carried out.
    sought: u64,
    events: Sender<PlayerEvent>,
    out: Output,
    /// Frames written to the ring.
    pushed: u64,
    /// The audible track.
    current: Option<Slot>,
    /// The following track once its audio is being queued behind the current one.
    next: Option<Slot>,
    /// The prepared track, loading or not yet.
    prepared: Option<(Track, Option<Deck>)>,
    reopened: Option<Instant>,
    /// Last callback count seen, and when it changed.
    beat: (u64, Instant),
    waves: Waves,
    replaygain: GainMode,
}

/// Opens the device and runs until shutdown. `ready` receives the outcome of opening.
pub(crate) fn run(
    commands: &Receiver<Command>,
    setup: Setup,
    ready: &Sender<Result<(), crate::PlayerError>>,
) {
    let Setup {
        controls,
        status,
        ahead,
        wave,
        events,
        backend,
        tuning,
    } = setup;
    let http = match Http::new(&tuning) {
        Ok(c) => c,
        Err(e) => {
            let _ = ready.send(Err(crate::PlayerError::Http(e.without_url().to_string())));
            return;
        }
    };
    let out = match backend.open(&controls) {
        Ok(o) => o,
        Err(e) => {
            let _ = ready.send(Err(crate::PlayerError::Output(e)));
            return;
        }
    };
    status
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .sample_rate = out.rate;
    let _ = ready.send(Ok(()));
    let mut engine = Engine {
        http,
        backend,
        tuning,
        controls,
        status,
        ahead,
        sought: 0,
        events,
        out,
        pushed: 0,
        current: None,
        next: None,
        prepared: None,
        reopened: None,
        beat: (0, Instant::now()),
        waves: Waves::new(wave, tuning.wave_every),
        replaygain: GainMode::Off,
    };
    loop {
        match commands.recv_timeout(Duration::from_millis(10)) {
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(command) => engine.handle(command),
            Err(RecvTimeoutError::Timeout) => {}
        }
        engine.tick();
    }
}

impl Engine {
    fn load(&self, track: Track, deck: Option<Deck>, at: Duration) -> Slot {
        let deck = deck.unwrap_or_else(|| self.spawn(&track, at));
        Slot {
            track,
            deck,
            epoch: 0,
            base: at,
            start: None,
            duration: None,
            tags: ReplayGain::default(),
            tap: None,
            pending: Vec::new(),
            offset: 0,
            ended: false,
            failed: false,
            announced: false,
        }
    }

    fn spawn(&self, track: &Track, at: Duration) -> Deck {
        Deck::spawn(&self.http, track, self.out.rate, self.out.channels, at)
    }

    fn handle(&mut self, command: Command) {
        self.announce();
        match command {
            Command::Play(track) => {
                self.clear();
                self.current = Some(self.load(track, None, Duration::ZERO));
            }
            Command::Stop => self.clear(),
            Command::Prepare(track) => {
                let chosen = self
                    .next
                    .as_ref()
                    .map(|n| &n.track)
                    .or(self.prepared.as_ref().map(|p| &p.0));
                if chosen.is_some_and(|c| track.as_ref().is_some_and(|t| t.token == c.token)) {
                    return;
                }
                // Audio of the old choice is already queued: rewind to where we are.
                if self.next.take_if(|n| n.start.is_none()).is_none() && self.next.is_some() {
                    let at = self.position();
                    self.next = None;
                    self.seek(at);
                }
                self.prepared = track.map(|t| (t, None));
            }
            Command::Seek(number, to) => {
                self.seek(to);
                self.sought = number;
            }
            // Heard once what is already queued has played.
            Command::ReplayGain(mode) => self.replaygain = mode,
            Command::Shutdown => {}
        }
    }

    fn clear(&mut self) {
        self.current = None;
        self.next = None;
        self.prepared = None;
        self.flush();
    }

    /// Discards queued audio. Nothing is pushed until the callback has done it.
    fn flush(&self) {
        self.controls.flush.fetch_add(1, Ordering::AcqRel);
    }

    fn flushing(&self) -> bool {
        self.controls.flush.load(Ordering::Acquire) != self.controls.flushed.load(Ordering::Acquire)
    }

    fn seek(&mut self, to: Duration) {
        if let Some(next) = self.next.take() {
            // Back to the current track; the queued one loads again later.
            self.prepared = Some((next.track, None));
        }
        let Some(mut slot) = self.current.take() else {
            return;
        };
        let to = slot.duration.map_or(to, |d| to.min(d));
        self.flush();
        slot.epoch += 1;
        slot.deck.seek(slot.epoch, to);
        slot.base = to;
        slot.start = None;
        slot.pending.clear();
        slot.offset = 0;
        slot.ended = false;
        if slot.failed {
            slot.deck = self.spawn(&slot.track, to);
            slot.epoch = 0;
            slot.tap = None;
            slot.failed = false;
        }
        self.current = Some(slot);
    }

    fn position(&self) -> Duration {
        let consumed = self.controls.consumed.load(Ordering::Acquire);
        self.current.as_ref().map_or(Duration::ZERO, |s| {
            let frames = s.start.map_or(0, |start| consumed.saturating_sub(start));
            let pos = s.base + Duration::from_secs_f64(frames as f64 / f64::from(self.out.rate));
            s.duration.map_or(pos, |d| pos.min(d))
        })
    }

    /// Moves decoded audio of one slot into the ring.
    fn feed(&mut self, slot: &mut Slot) {
        let channels = self.out.channels;
        loop {
            if slot.offset < slot.pending.len() {
                let free = self.out.ring.slots() / channels * channels;
                let n = free.min(slot.pending.len() - slot.offset);
                if n == 0 {
                    return;
                }
                slot.start.get_or_insert(self.pushed);
                // Applied on the way into the ring, so it changes exactly where
                // the track does and leaves the user's volume alone.
                let gain = ReplayGain::factor(self.replaygain, &slot.track.replay_gain, &slot.tags);
                for &v in &slot.pending[slot.offset..slot.offset + n] {
                    let _ = self.out.ring.push(v * gain);
                }
                slot.offset += n;
                self.pushed += (n / channels) as u64;
                continue;
            }
            if slot.ended {
                return;
            }
            match slot.deck.msgs.try_recv() {
                Ok(Msg::Duration(d)) => slot.duration = Some(d),
                Ok(Msg::Gain(tags)) => slot.tags = tags,
                Ok(Msg::Tap(tap)) => slot.tap = Some(tap),
                Ok(Msg::Pcm(epoch, pcm)) if epoch == slot.epoch => {
                    slot.pending = pcm;
                    slot.offset = 0;
                }
                Ok(Msg::End(epoch)) if epoch == slot.epoch => slot.ended = true,
                Ok(Msg::Pcm(..) | Msg::End(_)) => {}
                Ok(Msg::Failed(message)) => self.fail(slot, message),
                Err(TryRecvError::Disconnected) => self.fail(slot, Reason::PlaybackStopped),
                Err(TryRecvError::Empty) => return,
            }
        }
    }

    fn fail(&self, slot: &mut Slot, message: Reason) {
        slot.ended = true;
        slot.failed = true;
        let _ = self
            .events
            .send(PlayerEvent::Failed(slot.track.token, message));
    }

    fn tick(&mut self) {
        let beats = self.controls.beats.load(Ordering::Relaxed);
        if beats != self.beat.0 {
            self.beat = (beats, Instant::now());
        }
        let silent = self.current.is_some() && self.beat.1.elapsed() >= self.tuning.silence;
        if silent || self.out.dead.load(Ordering::SeqCst) {
            self.announce();
            self.reopen();
            self.beat.1 = Instant::now();
        }
        if !self.flushing() {
            self.advance();
        }
        let current = self.current.as_ref();
        self.waves.follow(
            current.map(|c| &c.track),
            current.and_then(|c| c.tap.as_ref()),
        );
        self.publish();
    }

    /// Moves on to the track that is audible now and reports that it started.
    /// Also done before anything that discards audio, or a start could be lost.
    fn announce(&mut self) {
        if self.flushing() {
            return;
        }
        let consumed = self.controls.consumed.load(Ordering::Acquire);
        let audible = |n: &Slot| n.start.is_some_and(|s| consumed > s);
        if self.next.as_ref().is_some_and(audible) {
            self.current = self.next.take();
        }
        if let Some(c) = &mut self.current
            && !c.announced
            && c.start.is_some_and(|s| consumed > s)
        {
            c.announced = true;
            let _ = self.events.send(PlayerEvent::Started(c.track.token));
        }
    }

    fn advance(&mut self) {
        // Feed the newest slot: the current one, or the next once it has taken over.
        if let Some(mut next) = self.next.take() {
            self.feed(&mut next);
            self.next = Some(next);
        } else if let Some(mut current) = self.current.take() {
            self.feed(&mut current);
            self.current = Some(current);
        }

        // A next track that failed, or turned out empty, before queuing audio is
        // dropped, so the current one still ends with `Finished`.
        self.next
            .take_if(|n| n.start.is_none() && (n.failed || n.ended && n.offset >= n.pending.len()));

        self.announce();

        let consumed = self.controls.consumed.load(Ordering::Acquire);
        let position = self.position();
        let Some(current) = &self.current else { return };
        // Load the prepared track ahead of time so the network leaves no gap.
        // Until audio arrives the duration is not known, not absent.
        let soon = current.ended
            || current.duration.map_or(current.start.is_some(), |d| {
                d.saturating_sub(position) < self.tuning.preload
            });
        if soon
            && self.next.is_none()
            && let Some((track, None)) = &self.prepared
        {
            let deck = self.spawn(track, Duration::ZERO);
            if let Some(p) = &mut self.prepared {
                p.1 = Some(deck);
            }
        }
        let drained = current.ended && current.offset >= current.pending.len();
        if !drained || self.next.is_some() {
            return;
        }
        if let Some((track, deck)) = self.prepared.take() {
            let slot = self.load(track, deck, Duration::ZERO);
            // A failed current track has no audio worth waiting for once drained.
            if self.current.as_ref().is_some_and(|c| c.start.is_none()) {
                self.current = Some(slot);
            } else {
                self.next = Some(slot);
            }
        } else if consumed >= self.pushed
            && let Some(done) = self.current.take()
            && !done.failed
        {
            let _ = self.events.send(PlayerEvent::Finished(done.track.token));
        }
    }

    /// Opens the device again and resumes, once; a second loss in a row is final.
    fn reopen(&mut self) {
        let at = self.position();
        let current = self.current.take();
        if let Some(next) = self.next.take() {
            self.prepared = Some((next.track, None));
        } else if let Some(p) = &mut self.prepared {
            p.1 = None;
        }
        let recent = self
            .reopened
            .is_some_and(|t| t.elapsed() < self.tuning.reopen_window);
        self.reopened = Some(Instant::now());
        let opened = if recent {
            Err(Reason::DeviceKeepsFailing)
        } else {
            self.backend.open(&self.controls)
        };
        match opened {
            Ok(out) => {
                self.out = out;
                self.pushed = 0;
                self.controls.flushed.store(
                    self.controls.flush.load(Ordering::Acquire),
                    Ordering::Release,
                );
                self.current = current.map(|c| {
                    let mut slot = self.load(c.track, None, at);
                    slot.announced = c.announced;
                    slot.duration = c.duration;
                    slot
                });
            }
            Err(e) => {
                self.out.dead.store(false, Ordering::SeqCst);
                self.prepared = None;
                if let Some(c) = current {
                    let message = Reason::OutputLost(Box::new(e));
                    let _ = self
                        .events
                        .send(PlayerEvent::Failed(c.track.token, message));
                }
            }
        }
    }

    fn publish(&self) {
        let consumed = self.controls.consumed.load(Ordering::Acquire);
        let state = match &self.current {
            None => PlayState::Stopped,
            Some(_) if self.controls.paused.load(Ordering::Relaxed) => PlayState::Paused,
            // Out of audio: still downloading, or the next track is not here yet.
            Some(c) if c.start.is_none() || consumed >= self.pushed => PlayState::Loading,
            Some(_) => PlayState::Playing,
        };
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        status.state = state;
        status.token = self.current.as_ref().map(|c| c.track.token);
        status.position = self.position();
        status.duration = self.current.as_ref().and_then(|c| c.duration);
        status.sample_rate = self.out.rate;
        let mut ahead = self.ahead.lock().unwrap_or_else(PoisonError::into_inner);
        // One asked for since is still to come.
        ahead.take_if(|(number, _)| *number <= self.sought);
    }
}
