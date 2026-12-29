//! The open interface seen by an agent: a private Unix socket where each line
//! is a tool call, answered with a line.
//!
//! The interface side is a [`Remote`]: what is asked becomes the same actions
//! the keyboard produces. Nothing about the server, the password or the files
//! of the user ever goes through here.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use acli_app::{Action, State};
use acli_domain::{Lang, PlayState, Text, no_such_scene, no_such_theme};
use acli_tui::Remote;
use serde_json::{Value, json};

const SOCKET: &str = "airsonic-cli.sock";
/// Longest line read from the other side.
const MAX_LINE: u64 = 64 * 1024;
/// Longest search, in characters.
const MAX_QUERY: usize = 200;
const WAIT: Duration = Duration::from_secs(5);

/// A tool call with valid arguments.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Call {
    NowPlaying,
    PlayPause,
    Next,
    Previous,
    Search(String),
    SetVolume(u8),
    SetTheme(String),
    SetScene(String),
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
            "set_volume" => {
                let percent = arguments.get("percent")?.as_u64()?;
                Self::SetVolume(u8::try_from(percent).ok().filter(|p| *p <= 100)?)
            }
            "set_theme" => Self::SetTheme(text("name")?),
            "set_scene" => Self::SetScene(text("name")?),
            _ => return None,
        })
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
    places(runtime, acli_config::state_dir())
}

struct Request {
    call: Call,
    reply: Sender<Reply>,
}

/// The listening side, living as long as the interface.
pub(crate) struct Control {
    requests: Receiver<Request>,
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
            queued: Vec::new(),
            path: path.clone(),
        }))
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Remote for Control {
    fn actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.queued)
    }

    fn publish(&mut self, state: &State) {
        // Collected first: what arrives meanwhile waits for the actions of
        // these to be applied.
        let waiting: Vec<_> = self.requests.try_iter().collect();
        for Request { call, reply } in waiting {
            let _ = reply.send(answer(state, call, &mut self.queued));
        }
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
    stream.set_read_timeout(Some(WAIT))?;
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
        let (reply, answered) = mpsc::channel();
        if requests.send(Request { call, reply }).is_err() {
            return Ok(());
        }
        let Ok(Reply { text, failed }) = answered.recv_timeout(WAIT) else {
            return Ok(());
        };
        writeln!(writer, "{}", json!({"text": text, "isError": failed}))?;
    }
}

/// Answers a call from `state`, queueing what it has to do.
fn answer(state: &State, call: Call, actions: &mut Vec<Action>) -> Reply {
    let lang = state.lang;
    match call {
        Call::NowPlaying => return Reply::ok(now_playing(state).to_string()),
        Call::PlayPause | Call::Next | Call::Previous if state.queue.entries.is_empty() => {
            return Reply::error(Text::NothingQueued.get(lang));
        }
        Call::PlayPause => actions.push(Action::PlayPause),
        Call::Next => actions.push(Action::Next),
        Call::Previous => actions.push(Action::Previous),
        Call::Search(query) => {
            let query: String = query
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_QUERY)
                .collect();
            if query.chars().count() < 2 {
                return Reply::error(Text::QueryTooShort.get(lang));
            }
            // The search box is out of reach in ambient mode.
            if state.ambient {
                actions.push(Action::Ambient);
            }
            actions.extend([Action::SearchCancel, Action::Search]);
            actions.extend(query.chars().map(Action::SearchChar));
            actions.push(Action::SearchSubmit);
        }
        Call::SetVolume(percent) => {
            actions.push(Action::SetVolume(f32::from(percent) / 100.0));
        }
        Call::SetTheme(name) => match state.themes.iter().position(|t| *t == name) {
            Some(i) => actions.push(Action::SetTheme(i)),
            None => return Reply::error(no_such_theme(lang, &name, &state.themes)),
        },
        Call::SetScene(name) => {
            if state.hide_stage || state.scenes.is_empty() {
                return Reply::error(Text::NoStage.get(lang));
            }
            match state.scenes.iter().position(|s| *s == name) {
                Some(i) => actions.push(Action::SetScene(i)),
                None => return Reply::error(no_such_scene(lang, &name, &state.scenes)),
            }
        }
    }
    Reply::ok(Text::Done.get(lang))
}

fn now_playing(state: &State) -> Value {
    let volume = (state.status.volume * 100.0).round() as u8;
    let Some(entry) = state.queue.current_entry() else {
        return json!({"state": "stopped", "volume_percent": volume});
    };
    let song = &entry.song;
    let playing = match state.status.state {
        PlayState::Playing | PlayState::Loading => "playing",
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

fn exchange(stream: &UnixStream, tool: &str, arguments: &Value) -> Option<Reply> {
    // Longer than the other side takes to give up.
    stream.set_read_timeout(Some(WAIT * 2)).ok()?;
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
