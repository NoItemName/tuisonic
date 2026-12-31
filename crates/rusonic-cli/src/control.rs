//! The open interface seen by an agent: a private Unix socket where each line
//! is a tool call, answered with a line.
//!
//! The interface side is a [`Remote`]: what is asked becomes the same actions
//! the keyboard produces, and the answer waits until the state shows their
//! effect. Nothing about the server, the password or the files of the user
//! ever goes through here.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use rusonic_cli_app::{Action, Load, State};
use rusonic_cli_domain::{
    Lang, PlayState, SearchResults, SongId, Text, no_such_scene, no_such_theme, playback_failed,
    search_failed,
};
use rusonic_cli_tui::Remote;
use serde_json::{Value, json};

const SOCKET: &str = "rusonic-cli.sock";
/// Longest line read from the other side.
const MAX_LINE: u64 = 64 * 1024;
/// Longest search, in characters.
const MAX_QUERY: usize = 200;
/// How long an action may take to show its effect.
const ACT_LIMIT: Duration = Duration::from_secs(8);
/// The same when the server is asked: one request alone may take 30 s.
const FETCH_LIMIT: Duration = Duration::from_secs(35);
/// How much longer each side further from the interface waits.
const GRACE: Duration = Duration::from_secs(5);
/// Most results of a search told per group.
const SONGS_TOLD: usize = 20;
const ALBUMS_TOLD: usize = 10;
const ARTISTS_TOLD: usize = 10;
/// Longest name told, in characters, so that an answer fits in a line.
const MAX_NAME: usize = 200;

/// A tool call with valid arguments.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Call {
    NowPlaying,
    PlayPause,
    Next,
    Previous,
    Search(String),
    PlayResult(String),
    SetVolume(u8),
    SetTheme(String),
    SetScene(String),
}

/// Calls of one lane are carried out one after another.
#[derive(Clone, Copy)]
enum Lane {
    Search,
    Playback,
    Volume,
    Theme,
    Scene,
}

impl Call {
    /// The call named by a tool and its arguments; `None` if either is wrong.
    pub(crate) fn parse(tool: &str, arguments: &Value) -> Option<Self> {
        if !(arguments.is_object() || arguments.is_null()) {
            return None;
        }
        let text = |key: &str| arguments.get(key)?.as_str().map(str::to_owned);
        Some(match tool {
            "now_playing" => Self::NowPlaying,
            "play_pause" => Self::PlayPause,
            "next" => Self::Next,
            "previous" => Self::Previous,
            "search" => Self::Search(text("query")?),
            "play_result" => Self::PlayResult(text("id")?),
            "set_volume" => {
                let percent = arguments.get("percent")?.as_u64()?;
                Self::SetVolume(u8::try_from(percent).ok().filter(|p| *p <= 100)?)
            }
            "set_theme" => Self::SetTheme(text("name")?),
            "set_scene" => Self::SetScene(text("name")?),
            _ => return None,
        })
    }

    /// How long the interface takes at most to answer.
    fn limit(&self) -> Duration {
        match self {
            Self::Search(_) | Self::PlayResult(_) => FETCH_LIMIT,
            _ => ACT_LIMIT,
        }
    }

    fn lane(&self) -> Lane {
        match self {
            Self::Search(_) => Lane::Search,
            Self::SetVolume(_) => Lane::Volume,
            Self::SetTheme(_) => Lane::Theme,
            Self::SetScene(_) => Lane::Scene,
            _ => Lane::Playback,
        }
    }
}

/// What a call is answered with.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) text: String,
    pub(crate) failed: bool,
}

impl Reply {
    pub(crate) fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            failed: false,
        }
    }

    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            failed: true,
        }
    }
}

/// A place for the socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    path: PathBuf,
    /// The directory is the application's own, to be created and kept private.
    own_dir: bool,
}

/// Where the socket may be, best first: the runtime directory of the session,
/// else the state directory of the application.
pub(crate) fn places(runtime: Option<PathBuf>, state: Option<PathBuf>) -> Vec<Place> {
    let runtime = runtime
        .filter(|dir| dir.is_absolute() && dir.is_dir())
        .map(|dir| Place {
            path: dir.join(SOCKET),
            own_dir: false,
        });
    let state = state.map(|dir| Place {
        path: dir.join(SOCKET),
        own_dir: true,
    });
    runtime.into_iter().chain(state).collect()
}

/// The places for this user.
pub(crate) fn user_places() -> Vec<Place> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    places(runtime, rusonic_cli_config::state_dir())
}

struct Request {
    call: Call,
    reply: Sender<Reply>,
}

/// What a call under way waits to see in the state.
enum Goal {
    /// The results of the search of this generation, once it is known.
    Search {
        query: String,
        generation: Option<u64>,
    },
    Paused,
    Track(Track),
    /// The songs of an album, to be played from the first.
    Album {
        failures: u64,
    },
    Volume(u8),
    Theme(String),
    Scene(String),
}

/// The current track of the queue coming out of the player.
struct Track {
    /// Its queue entry, known once the actions were applied.
    target: Option<u64>,
    /// The song it has to be, when one was chosen.
    song: Option<SongId>,
    /// Playback failures before the call.
    failures: u64,
    /// Entry and position before the call: the same entry has to start over.
    from: Option<(u64, Duration)>,
    /// Whether ending up paused is fine too.
    paused: bool,
}

/// A call not answered yet.
struct Pending {
    call: Call,
    reply: Sender<Reply>,
    deadline: Instant,
    /// `None` while waiting for another call to be done.
    goal: Option<Goal>,
    /// Its actions were handed to the interface.
    sent: bool,
}

/// The listening side, living as long as the interface.
pub(crate) struct Control {
    requests: Receiver<Request>,
    pending: Vec<Pending>,
    queued: Vec<Action>,
    path: PathBuf,
}

impl Control {
    /// Listens in the first of `places`. `None` if there is nowhere to, or if
    /// another interface is already listening there.
    pub(crate) fn open(places: &[Place]) -> io::Result<Option<Self>> {
        let Some(Place { path, own_dir }) = places.first() else {
            return Ok(None);
        };
        if *own_dir && let Some(dir) = path.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        match UnixStream::connect(path) {
            Ok(_) => return Ok(None),
            // Left behind by a session that did not end well.
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(path)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        let (sender, requests) = mpsc::channel();
        thread::Builder::new()
            .name("control".into())
            .spawn(move || accept(&listener, &sender))?;
        Ok(Some(Self {
            requests,
            pending: Vec::new(),
            queued: Vec::new(),
            path: path.clone(),
        }))
    }

    /// Takes in new calls, answers those that can be at `now` and starts those
    /// whose turn has come.
    fn advance(&mut self, state: &State, now: Instant) {
        for Request { call, reply } in self.requests.try_iter() {
            if call == Call::NowPlaying {
                let _ = reply.send(Reply::ok(now_playing(state).to_string()));
                continue;
            }
            let deadline = now + call.limit();
            self.pending.push(Pending {
                call,
                reply,
                deadline,
                goal: None,
                sent: false,
            });
        }
        let lang = state.lang;
        self.pending.retain_mut(|p| {
            let settled = match &mut p.goal {
                Some(goal) if p.sent => check(state, goal),
                _ => None,
            };
            let settled = settled.or_else(|| {
                let why = match p.goal {
                    Some(_) => Text::Unconfirmed,
                    None => Text::Busy,
                };
                (now >= p.deadline).then(|| Reply::error(why.get(lang)))
            });
            // Nobody may be listening any more.
            settled.map(|reply| p.reply.send(reply)).is_none()
        });
        let mut busy = [false; 5];
        for p in self.pending.iter().filter(|p| p.goal.is_some()) {
            busy[p.call.lane() as usize] = true;
        }
        let queued = &mut self.queued;
        self.pending.retain_mut(|p| {
            if p.goal.is_some() {
                return true;
            }
            let lane = p.call.lane() as usize;
            // The results it refers to are those of the search under way.
            let waits = matches!(p.call, Call::PlayResult(_)) && busy[Lane::Search as usize];
            if busy[lane] || waits {
                busy[lane] = true;
                return true;
            }
            match start(state, &p.call, queued) {
                Ok(goal) => {
                    p.goal = Some(goal);
                    busy[lane] = true;
                    true
                }
                Err(reply) => {
                    let _ = p.reply.send(reply);
                    false
                }
            }
        });
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Remote for Control {
    fn actions(&mut self) -> Vec<Action> {
        for p in &mut self.pending {
            p.sent |= p.goal.is_some();
        }
        std::mem::take(&mut self.queued)
    }

    fn publish(&mut self, state: &State) {
        self.advance(state, Instant::now());
    }
}

fn accept(listener: &UnixListener, requests: &Sender<Request>) {
    for stream in listener.incoming().flatten() {
        let requests = requests.clone();
        thread::spawn(move || drop(serve(&stream, &requests)));
    }
}

/// Answers the lines of one connection.
fn serve(stream: &UnixStream, requests: &Sender<Request>) -> io::Result<()> {
    stream.set_read_timeout(Some(GRACE))?;
    let mut reader = BufReader::new(stream);
    let mut writer = stream;
    loop {
        let mut line = String::new();
        if (&mut reader).take(MAX_LINE).read_line(&mut line)? == 0 {
            return Ok(());
        }
        let call = serde_json::from_str::<Value>(&line)
            .ok()
            .and_then(|v| Call::parse(v["tool"].as_str()?, &v["arguments"]));
        // Something that is not a call ends the conversation.
        let Some(call) = call else { return Ok(()) };
        let patience = call.limit() + GRACE;
        let (reply, answered) = mpsc::channel();
        if requests.send(Request { call, reply }).is_err() {
            return Ok(());
        }
        let Ok(Reply { text, failed }) = answered.recv_timeout(patience) else {
            return Ok(());
        };
        writeln!(writer, "{}", json!({"text": text, "isError": failed}))?;
    }
}

/// Queues what a call has to do and tells what to wait for, or answers it
/// right away when there is nothing to do.
fn start(state: &State, call: &Call, actions: &mut Vec<Action>) -> Result<Goal, Reply> {
    let lang = state.lang;
    let refuse = |text: Text| Err(Reply::error(text.get(lang)));
    let empty = state.queue.entries.is_empty();
    let position = state.status.position;
    let track = |song, paused, from| {
        Goal::Track(Track {
            target: None,
            song,
            failures: state.play_failure.count,
            from,
            paused,
        })
    };
    let from = state.status.token.map(|token| (token, position));
    Ok(match call {
        // Answered as soon as it arrives.
        Call::NowPlaying => return Err(Reply::ok(now_playing(state).to_string())),
        Call::PlayPause | Call::Next | Call::Previous if empty => {
            return refuse(Text::NothingQueued);
        }
        Call::PlayPause => {
            actions.push(Action::PlayPause);
            match state.status.state {
                PlayState::Playing | PlayState::Loading => Goal::Paused,
                PlayState::Paused | PlayState::Stopped => track(None, false, None),
            }
        }
        Call::Next => {
            if state.queue.step(1, true).is_none() {
                return refuse(Text::NoNextTrack);
            }
            actions.push(Action::Next);
            track(None, true, from)
        }
        Call::Previous => {
            let restart = position > Duration::from_secs(3);
            if state.status.state == PlayState::Stopped
                && (restart || state.queue.step(-1, true).is_none())
            {
                return refuse(Text::NothingAudible);
            }
            actions.push(Action::Previous);
            track(None, true, from)
        }
        Call::Search(query) => {
            let query: String = query
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_QUERY)
                .collect();
            if query.chars().count() < 2 {
                return refuse(Text::QueryTooShort);
            }
            // The search box is out of reach in ambient mode.
            if state.ambient {
                actions.push(Action::Ambient);
            }
            actions.extend([Action::SearchCancel, Action::Search]);
            actions.extend(query.chars().map(Action::SearchChar));
            actions.extend([Action::SearchSubmit, Action::KeepSearch]);
            Goal::Search {
                query,
                generation: None,
            }
        }
        Call::PlayResult(id) => {
            let Some(Load::Ready(found)) = state.remote_search.as_ref().map(|s| &s.results) else {
                return refuse(Text::NoSearch);
            };
            match id.split_once(':') {
                Some(("song", id)) => {
                    let Some(i) = found.songs.iter().position(|s| s.id.as_str() == id) else {
                        return refuse(Text::UnknownResult);
                    };
                    actions.push(Action::PlayFound(i));
                    track(Some(found.songs[i].id.clone()), true, None)
                }
                Some(("album", id)) => {
                    let Some(i) = found.albums.iter().position(|a| a.id.as_str() == id) else {
                        return refuse(Text::UnknownResult);
                    };
                    actions.push(Action::PlayAlbum(i));
                    Goal::Album {
                        failures: state.play_failure.count,
                    }
                }
                Some(("artist", _)) => return refuse(Text::ArtistNotPlayable),
                _ => return refuse(Text::UnknownResult),
            }
        }
        Call::SetVolume(percent) => {
            actions.push(Action::SetVolume(f32::from(*percent) / 100.0));
            Goal::Volume(*percent)
        }
        Call::SetTheme(name) => match state.themes.iter().position(|t| t == name) {
            Some(i) => {
                actions.push(Action::SetTheme(i));
                Goal::Theme(name.clone())
            }
            None => return Err(Reply::error(no_such_theme(lang, name, &state.themes))),
        },
        Call::SetScene(name) => {
            if state.hide_stage || state.scenes.is_empty() {
                return refuse(Text::NoStage);
            }
            match state.scenes.iter().position(|s| s == name) {
                Some(i) => {
                    actions.push(Action::SetScene(i));
                    Goal::Scene(name.clone())
                }
                None => return Err(Reply::error(no_such_scene(lang, name, &state.scenes))),
            }
        }
    })
}

/// The answer to a call whose actions were applied, once the state has one.
fn check(state: &State, goal: &mut Goal) -> Option<Reply> {
    let lang = state.lang;
    let interrupted = || Some(Reply::error(Text::Interrupted.get(lang)));
    match goal {
        Goal::Search { query, generation } => {
            let Some(search) = &state.remote_search else {
                return interrupted();
            };
            if *generation.get_or_insert(search.generation) != search.generation {
                return interrupted();
            }
            match &search.results {
                Load::Loading => None,
                Load::Failed(e) => Some(Reply::error(search_failed(lang, &redact(e)))),
                Load::Ready(found) => Some(Reply::ok(results(lang, query, found))),
            }
        }
        Goal::Paused => (state.status.state == PlayState::Paused)
            .then(|| Reply::ok(now_playing(state).to_string())),
        Goal::Track(track) => check_track(state, track),
        Goal::Album { failures } => match state.album_play.as_ref().map(|a| &a.1) {
            None => interrupted(),
            Some(Load::Loading) => None,
            Some(Load::Failed(e)) => Some(Reply::error(playback_failed(lang, &redact(e)))),
            Some(Load::Ready(())) => {
                let mut track = Track {
                    target: None,
                    song: None,
                    failures: *failures,
                    from: None,
                    paused: true,
                };
                let reply = check_track(state, &mut track);
                *goal = Goal::Track(track);
                reply
            }
        },
        Goal::Volume(percent) => {
            let now = (state.status.volume * 100.0).round() as u8;
            (now == *percent).then(|| Reply::ok(json!({"volume_percent": now}).to_string()))
        }
        Goal::Theme(name) => {
            (state.theme_name() == name).then(|| Reply::ok(json!({"theme": name}).to_string()))
        }
        Goal::Scene(name) => (state.scene_shown.as_deref() == Some(name.as_str()))
            .then(|| Reply::ok(json!({"scene": name}).to_string())),
    }
}

fn check_track(state: &State, track: &mut Track) -> Option<Reply> {
    let lang = state.lang;
    let current = state.queue.current_entry();
    if track.target.is_none() {
        match current {
            Some(e) if track.song.as_ref().is_none_or(|id| *id == e.song.id) => {
                track.target = Some(e.token);
            }
            _ => return Some(Reply::error(Text::Interrupted.get(lang))),
        }
    }
    let target = track.target;
    let failure = &state.play_failure;
    if failure.count > track.failures && Some(failure.token) == target {
        let why = redact(&failure.reason);
        return Some(Reply::error(playback_failed(lang, &why)));
    }
    // Something else was chosen before this one was heard.
    if current.map(|e| e.token) != target {
        return Some(Reply::error(Text::Unconfirmed.get(lang)));
    }
    let status = &state.status;
    let audible = match status.state {
        PlayState::Playing => true,
        PlayState::Paused => track.paused,
        PlayState::Loading | PlayState::Stopped => false,
    };
    let restarted = track.from.is_none_or(|(token, position)| {
        Some(token) != target
            || status.position < position
            || status.position < Duration::from_secs(1)
    });
    (status.token == target && audible && restarted)
        .then(|| Reply::ok(now_playing(state).to_string()))
}

/// The results of a search, with the ids `play_result` takes.
fn results(lang: Lang, query: &str, found: &SearchResults) -> String {
    if found.artists.is_empty() && found.albums.is_empty() && found.songs.is_empty() {
        return Text::NoResults.get(lang).to_owned();
    }
    let short = |text: &str| text.chars().take(MAX_NAME).collect::<String>();
    let songs: Vec<_> = found
        .songs
        .iter()
        .take(SONGS_TOLD)
        .map(|s| {
            json!({
                "id": format!("song:{}", s.id),
                "title": short(&s.title),
                "artist": s.artist.as_deref().map(short),
                "album": s.album.as_deref().map(short),
                "duration_seconds": s.duration.map(|d| d.as_secs()),
            })
        })
        .collect();
    let albums: Vec<_> = found
        .albums
        .iter()
        .take(ALBUMS_TOLD)
        .map(|a| {
            json!({
                "id": format!("album:{}", a.id),
                "name": short(&a.name),
                "artist": a.artist.as_deref().map(short),
            })
        })
        .collect();
    let artists: Vec<_> = found
        .artists
        .iter()
        .take(ARTISTS_TOLD)
        .map(|a| json!({"id": format!("artist:{}", a.id), "name": short(&a.name)}))
        .collect();
    json!({"query": query, "songs": songs, "albums": albums, "artists": artists}).to_string()
}

/// An error message without what could be a path or an address.
fn redact(message: &str) -> String {
    let words = message.split_whitespace();
    let clean: Vec<_> = words
        .map(|w| if w.contains(['/', '\\']) { "…" } else { w })
        .collect();
    clean.join(" ")
}

fn now_playing(state: &State) -> Value {
    let volume = (state.status.volume * 100.0).round() as u8;
    let Some(entry) = state.queue.current_entry() else {
        return json!({"state": "stopped", "volume_percent": volume});
    };
    let song = &entry.song;
    let playing = match state.status.state {
        PlayState::Playing => "playing",
        PlayState::Loading => "loading",
        PlayState::Paused => "paused",
        PlayState::Stopped => "stopped",
    };
    json!({
        "state": playing,
        "title": song.title,
        "artist": song.artist,
        "album": song.album,
        "position_seconds": state.status.position.as_secs(),
        "duration_seconds": state.status.duration.or(song.duration).map(|d| d.as_secs()),
        "volume_percent": volume,
    })
}

/// Sends a call to the open interface and waits for its answer.
pub(crate) fn forward(places: &[Place], tool: &str, arguments: &Value, lang: Lang) -> Reply {
    let Some(stream) = places.iter().find_map(|p| connect(&p.path)) else {
        return Reply::error(Text::NotRunning.get(lang));
    };
    exchange(&stream, tool, arguments).unwrap_or_else(|| Reply::error(Text::NoAnswer.get(lang)))
}

fn connect(path: &Path) -> Option<UnixStream> {
    UnixStream::connect(path).ok()
}

/// Longer than the other side takes to give up.
fn patience(tool: &str, arguments: &Value) -> Duration {
    Call::parse(tool, arguments).map_or(ACT_LIMIT, |c| c.limit()) + GRACE * 2
}

fn exchange(stream: &UnixStream, tool: &str, arguments: &Value) -> Option<Reply> {
    stream
        .set_read_timeout(Some(patience(tool, arguments)))
        .ok()?;
    let mut writer = stream;
    writeln!(writer, "{}", json!({"tool": tool, "arguments": arguments})).ok()?;
    let mut line = String::new();
    BufReader::new(stream)
        .take(MAX_LINE)
        .read_line(&mut line)
        .ok()?;
    let value: Value = serde_json::from_str(&line).ok()?;
    Some(Reply {
        text: value["text"].as_str()?.to_owned(),
        failed: value["isError"].as_bool()?,
    })
}

/// Several remotes as one.
pub(crate) struct Remotes(pub(crate) Vec<Box<dyn Remote>>);

impl Remote for Remotes {
    fn actions(&mut self) -> Vec<Action> {
        self.0.iter_mut().flat_map(|r| r.actions()).collect()
    }

    fn publish(&mut self, state: &State) {
        for remote in &mut self.0 {
            remote.publish(state);
        }
    }
}

#[cfg(test)]
mod tests;
