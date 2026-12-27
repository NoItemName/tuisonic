//! The player on D-Bus, as the MPRIS specification describes it:
//! <https://specifications.freedesktop.org/mpris-spec/latest/>.
//!
//! The interface only leaves the state in [`Served`], which answers the desktop.
//! A thread of its own sends the signals, and connects again if the bus is lost.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use zbus::{
    blocking::Connection,
    fdo::{self, RequestNameFlags},
    interface,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, Value},
};

use crate::{MediaCommand, NowPlaying, Status};

const PATH: &str = "/org/mpris/MediaPlayer2";
const NAME: &str = "org.mpris.MediaPlayer2.airsonic_cli";
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
/// The first wait before connecting again; it doubles up to [`SLOWEST_RETRY`].
const RETRY: Duration = Duration::from_secs(1);
const SLOWEST_RETRY: Duration = Duration::from_secs(60);
/// How far the position may be from the expected one before it is a jump.
const SLACK: i64 = 1_000_000;

/// Something the desktop has to be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Metadata,
    Status,
    Volume,
    /// The position jumped to this many microseconds.
    Seeked(i64),
}

/// What wakes up the service thread.
enum Event {
    Changed(Change),
    /// The connection to the bus was closed.
    Lost,
    Quit,
}

#[derive(Default)]
struct Song {
    track: Option<u64>,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    /// Length in microseconds.
    length: Option<i64>,
}

/// The state as the desktop sees it.
struct Served {
    song: Song,
    status: Status,
    /// Position in microseconds, and when it was told.
    position: i64,
    at: Instant,
    volume: f64,
}

type Shared = Arc<Mutex<Served>>;

fn lock(served: &Shared) -> MutexGuard<'_, Served> {
    served.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Microseconds as D-Bus wants them, if they fit: lengths come from the server.
fn micros(time: Duration) -> Option<i64> {
    i64::try_from(time.as_micros()).ok()
}

fn track_path(track: Option<u64>) -> ObjectPath<'static> {
    track
        .and_then(|t| ObjectPath::try_from(format!("/org/airsonic_cli/track/{t}")).ok())
        .unwrap_or_else(|| ObjectPath::from_static_str_unchecked(NO_TRACK))
}

impl Served {
    fn new(at: Instant) -> Self {
        Self {
            song: Song::default(),
            status: Status::Stopped,
            position: 0,
            at,
            volume: 0.0,
        }
    }

    /// Takes the current state; returns what the desktop has to be told.
    fn update(&mut self, now: &NowPlaying<'_>, at: Instant) -> Vec<Change> {
        let mut changes = Vec::new();
        let length = now.duration.and_then(micros);
        // Lengths get more precise while loading; only whole seconds matter.
        let seconds = |length: Option<i64>| length.map(|l| l / 1_000_000);
        let same_track = self.song.track == now.track;
        if !same_track || seconds(self.song.length) != seconds(length) {
            let owned = |text: Option<&str>| text.map(str::to_owned);
            self.song = Song {
                track: now.track,
                title: owned(now.title),
                artist: owned(now.artist),
                album: owned(now.album),
                length,
            };
            changes.push(Change::Metadata);
        }

        let position = micros(now.position).unwrap_or(i64::MAX);
        let ran = match self.status {
            Status::Playing => micros(at.saturating_duration_since(self.at)).unwrap_or(i64::MAX),
            Status::Paused | Status::Stopped => 0,
        };
        let latest = self.position.saturating_add(ran).saturating_add(SLACK);
        let jumped = position > latest || position.saturating_add(SLACK) < self.position;
        if same_track && now.track.is_some() && jumped {
            changes.push(Change::Seeked(position));
        }
        (self.position, self.at) = (position, at);

        if self.status != now.status {
            self.status = now.status;
            changes.push(Change::Status);
        }
        // Two decimals, so that clients do not see the noise of f32.
        let volume = (f64::from(now.volume) * 100.0).round() / 100.0;
        if self.volume != volume {
            self.volume = volume;
            changes.push(Change::Volume);
        }
        changes
    }
}

/// The application itself.
struct Root {
    commands: Sender<MediaCommand>,
}

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}

    fn quit(&self) {
        let _ = self.commands.send(MediaCommand::Quit);
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        "airsonic-cli"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

/// The playback controls.
struct Player {
    served: Shared,
    commands: Sender<MediaCommand>,
}

impl Player {
    fn send(&self, command: MediaCommand) {
        // Without anybody listening the application is on its way out.
        let _ = self.commands.send(command);
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        self.send(MediaCommand::Next);
    }

    fn previous(&self) {
        self.send(MediaCommand::Previous);
    }

    fn pause(&self) {
        self.send(MediaCommand::Pause);
    }

    fn play_pause(&self) {
        self.send(MediaCommand::PlayPause);
    }

    fn stop(&self) {
        self.send(MediaCommand::Stop);
    }

    fn play(&self) {
        self.send(MediaCommand::Play);
    }

    fn seek(&self, offset: i64) {
        self.send(MediaCommand::SeekBy(offset));
    }

    /// Ignored, as specified, for another track or out of its limits.
    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        let valid = {
            let served = lock(&self.served);
            served.song.track.is_some()
                && track_id == track_path(served.song.track)
                && served.song.length.is_none_or(|length| position <= length)
        };
        if let (true, Ok(position)) = (valid, u64::try_from(position)) {
            self.send(MediaCommand::SetPosition(Duration::from_micros(position)));
        }
    }

    fn open_uri(&self, _uri: &str) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("only the library plays".into()))
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match lock(&self.served).status {
            Status::Playing => "Playing",
            Status::Paused => "Paused",
            Status::Stopped => "Stopped",
        }
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&'static str, Value<'static>> {
        let served = lock(&self.served);
        let song = &served.song;
        let mut metadata = HashMap::from([("mpris:trackid", track_path(song.track).into())]);
        if let Some(length) = song.length {
            metadata.insert("mpris:length", length.into());
        }
        if let Some(title) = &song.title {
            metadata.insert("xesam:title", title.clone().into());
        }
        if let Some(artist) = &song.artist {
            metadata.insert("xesam:artist", vec![artist.clone()].into());
        }
        if let Some(album) = &song.album {
            metadata.insert("xesam:album", album.clone().into());
        }
        metadata
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        lock(&self.served).volume
    }

    /// Only asks for it: the value served changes when the player takes it.
    #[zbus(property)]
    fn set_volume(&self, volume: f64) {
        if volume.is_finite() {
            self.send(MediaCommand::SetVolume(volume.max(0.0) as f32));
        }
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        lock(&self.served).position
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

/// Takes the usual name, or one of its own if another instance has it.
fn take_name(bus: &Connection) -> zbus::Result<()> {
    let take = |name: &str| {
        bus.request_name_with_flags(name, RequestNameFlags::DoNotQueue.into())
            .map(drop)
    };
    match take(NAME) {
        Err(zbus::Error::NameTaken) => take(&format!("{NAME}.instance{}", std::process::id())),
        result => result,
    }
}

fn emit(bus: &Connection, change: Change) -> zbus::Result<()> {
    let player = bus.object_server().interface::<_, Player>(PATH)?;
    let emitter = player.signal_emitter();
    zbus::block_on(async {
        match change {
            Change::Metadata => player.get().metadata_changed(emitter).await,
            Change::Status => player.get().playback_status_changed(emitter).await,
            Change::Volume => player.get().volume_changed(emitter).await,
            Change::Seeked(position) => Player::seeked(emitter, position).await,
        }
    })
}

/// Everything needed to be on the bus, now and after losing it.
struct Service {
    served: Shared,
    commands: Sender<MediaCommand>,
    events: Sender<Event>,
}

impl Service {
    fn connect(&self) -> zbus::Result<Connection> {
        let bus = Connection::session()?;
        let commands = self.commands.clone();
        bus.object_server().at(PATH, Root { commands })?;
        let player = Player {
            served: Arc::clone(&self.served),
            commands: self.commands.clone(),
        };
        bus.object_server().at(PATH, player)?;
        take_name(&bus)?;
        let (watched, events) = (bus.clone(), self.events.clone());
        thread::Builder::new()
            .name("mpris-watch".into())
            .spawn(move || {
                watched.closed();
                let _ = events.send(Event::Lost);
            })?;
        Ok(bus)
    }

    /// Sends signals until told to quit, connecting again when needed.
    fn run(self, bus: Connection, events: &Receiver<Event>) {
        let mut bus = Some(bus);
        let (mut wait, mut due) = (RETRY, Instant::now());
        loop {
            let event = if bus.is_some() {
                events.recv().map_err(RecvTimeoutError::from)
            } else {
                events.recv_timeout(due.saturating_duration_since(Instant::now()))
            };
            match event {
                Ok(Event::Changed(change)) => {
                    // A failure means the bus is gone, and `Lost` is coming.
                    // Whoever connects later reads the state from scratch.
                    let _ = bus.as_ref().map(|bus| emit(bus, change));
                }
                Ok(Event::Lost) => {
                    bus = None;
                    (wait, due) = (RETRY, Instant::now() + RETRY);
                }
                Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    bus = self.connect().ok();
                    wait = (wait * 2).min(SLOWEST_RETRY);
                    due = Instant::now() + wait;
                }
            }
        }
        // Closing ends the thread that watches the connection.
        let _ = bus.map(Connection::close);
    }
}

/// Handle to the desktop media controls. Dropping it leaves the bus.
pub struct MediaControls {
    served: Shared,
    events: Sender<Event>,
}

impl MediaControls {
    /// Registers the player on the session bus; `None` if there is none.
    pub fn start() -> Option<(Self, Receiver<MediaCommand>)> {
        let (commands, received) = mpsc::channel();
        let (events, woken) = mpsc::channel();
        let served = Arc::new(Mutex::new(Served::new(Instant::now())));
        let service = Service {
            served: Arc::clone(&served),
            commands,
            events: events.clone(),
        };
        let bus = service.connect().ok()?;
        thread::Builder::new()
            .name("mpris".into())
            .spawn(move || service.run(bus, &woken))
            .ok()?;
        Some((Self { served, events }, received))
    }

    /// Publishes whatever changed since the last call.
    pub fn update(&mut self, now: &NowPlaying<'_>) {
        let changes = lock(&self.served).update(now, Instant::now());
        for change in changes {
            let _ = self.events.send(Event::Changed(change));
        }
    }
}

impl Drop for MediaControls {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Quit);
    }
}

#[cfg(test)]
mod tests;
