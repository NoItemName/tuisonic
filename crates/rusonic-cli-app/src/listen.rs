//! How long each song has really been heard, for scrobbling.

use std::time::Duration;

use rusonic_cli_domain::{PlayState, SongId};

use crate::{Effect, State};

/// Shorter songs are not told to the server.
const SHORTEST: Duration = Duration::from_secs(30);
/// Enough for any song, however long.
const ENOUGH: Duration = Duration::from_secs(240);

/// One playing of a song.
#[derive(Debug)]
pub(crate) struct Listen {
    token: u64,
    id: SongId,
    duration: Option<Duration>,
    /// Time it has been coming out, whatever was skipped or repeated.
    heard: Duration,
    submitted: bool,
}

fn worth_telling(duration: Option<Duration>) -> bool {
    duration.is_none_or(|d| d >= SHORTEST)
}

/// A track became audible: a new playing begins.
pub(crate) fn started(state: &mut State, token: u64, fx: &mut Vec<Effect>) {
    let Some(i) = state.queue.index_of(token) else {
        return;
    };
    let song = &state.queue.entries[i].song;
    let listen = Listen {
        token,
        id: song.id.clone(),
        duration: song.duration,
        heard: Duration::ZERO,
        submitted: false,
    };
    if state.scrobble && worth_telling(listen.duration) {
        fx.push(Effect::Scrobble(listen.id.clone(), false));
    }
    state.listen = Some(listen);
}

/// Counts `dt` if the song is coming out, and submits it once half of it or
/// four minutes were heard.
pub(crate) fn tick(state: &mut State, dt: Duration, fx: &mut Vec<Effect>) {
    let status = &state.status;
    let Some(listen) = &mut state.listen else {
        return;
    };
    if status.state != PlayState::Playing || status.token != Some(listen.token) {
        return;
    }
    listen.heard += dt;
    let duration = listen.duration.or(status.duration);
    let needed = duration.map_or(ENOUGH, |d| (d / 2).min(ENOUGH));
    if state.scrobble && !listen.submitted && worth_telling(duration) && listen.heard >= needed {
        listen.submitted = true;
        fx.push(Effect::Scrobble(listen.id.clone(), true));
    }
}
