//! The desktop media controls seen by the interface as a remote.

use std::sync::mpsc::Receiver;

use rusonic_cli_app::{Action, State};
use rusonic_cli_desktop::{MediaCommand, MediaControls, NowPlaying, Status};
use rusonic_cli_domain::PlayState;
use rusonic_cli_tui::Remote;

/// Where the player state is published.
pub(crate) trait Publish {
    fn update(&mut self, now: &NowPlaying<'_>);
}

impl Publish for MediaControls {
    fn update(&mut self, now: &NowPlaying<'_>) {
        self.update(now);
    }
}

/// Connects the desktop media controls with the interface.
pub(crate) struct Desktop<P> {
    pub(crate) controls: P,
    pub(crate) commands: Receiver<MediaCommand>,
}

impl<P: Publish> Remote for Desktop<P> {
    fn actions(&mut self) -> Vec<Action> {
        self.commands.try_iter().map(action).collect()
    }

    fn publish(&mut self, state: &State) {
        self.controls.update(&now_playing(state));
    }
}

fn action(command: MediaCommand) -> Action {
    match command {
        MediaCommand::PlayPause => Action::PlayPause,
        MediaCommand::Play => Action::Play,
        MediaCommand::Pause => Action::Pause,
        MediaCommand::Stop => Action::Stop,
        MediaCommand::Next => Action::Next,
        MediaCommand::Previous => Action::Previous,
        MediaCommand::SeekBy(micros) => Action::SeekBy(micros),
        MediaCommand::SetPosition(to) => Action::SeekTo(to),
        MediaCommand::SetVolume(volume) => Action::SetVolume(volume),
        MediaCommand::Quit => Action::Quit,
    }
}

fn now_playing(state: &State) -> NowPlaying<'_> {
    let entry = state.queue.current_entry();
    let song = entry.map(|e| &e.song);
    NowPlaying {
        track: entry.map(|e| e.token),
        title: song.map(|s| s.title.as_str()),
        artist: song.and_then(|s| s.artist.as_deref()),
        album: song.and_then(|s| s.album.as_deref()),
        duration: state.status.duration.or_else(|| song?.duration),
        status: match state.status.state {
            PlayState::Playing | PlayState::Loading => Status::Playing,
            PlayState::Paused => Status::Paused,
            PlayState::Stopped => Status::Stopped,
        },
        position: state.status.position,
        volume: state.status.volume,
    }
}

#[cfg(test)]
mod tests;
