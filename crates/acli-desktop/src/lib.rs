//! Desktop media controls: MPRIS over D-Bus.
//!
//! Only the free desktop backend is wired; elsewhere [`MediaControls::start`]
//! reports that there are no controls. No cover is published: its URL is signed
//! and every program in the session could read it.

use std::time::Duration;

#[cfg(not(all(unix, not(target_os = "macos"))))]
use std::sync::mpsc::Receiver;

#[cfg(all(unix, not(target_os = "macos")))]
mod mpris;
#[cfg(all(unix, not(target_os = "macos")))]
pub use mpris::MediaControls;

/// A request coming from the desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCommand {
    /// Toggle between playing and paused.
    PlayPause,
    /// Start or resume.
    Play,
    /// Pause.
    Pause,
    /// Stop.
    Stop,
    /// Next track.
    Next,
    /// Previous track.
    Previous,
    /// Seek by a signed number of microseconds.
    SeekBy(i64),
    /// Seek to a position of the track.
    SetPosition(Duration),
    /// Set the volume, nominally from 0.0 to 1.0.
    SetVolume(f32),
    /// Close the application.
    Quit,
}

/// Playback state to publish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Audio is playing or about to.
    Playing,
    /// Paused.
    Paused,
    /// Nothing is playing.
    Stopped,
}

/// What the desktop is told about the player.
#[derive(Clone, Copy, Debug)]
pub struct NowPlaying<'a> {
    /// Identifies the current queue entry.
    pub track: Option<u64>,
    /// Song title.
    pub title: Option<&'a str>,
    /// Artist name.
    pub artist: Option<&'a str>,
    /// Album name.
    pub album: Option<&'a str>,
    /// Length of the track.
    pub duration: Option<Duration>,
    /// Playback state.
    pub status: Status,
    /// Position in the track.
    pub position: Duration,
    /// Volume from 0.0 to 1.0.
    pub volume: f32,
}

/// Stand-in where there is no supported backend.
#[cfg(not(all(unix, not(target_os = "macos"))))]
pub struct MediaControls;

#[cfg(not(all(unix, not(target_os = "macos"))))]
impl MediaControls {
    /// Always `None` on this platform.
    pub fn start() -> Option<(Self, Receiver<MediaCommand>)> {
        None
    }

    /// Does nothing on this platform.
    pub fn update(&mut self, _now: &NowPlaying<'_>) {}
}
