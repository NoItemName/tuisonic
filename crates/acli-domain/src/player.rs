//! What plays the music.

use std::sync::Arc;
use std::time::Duration;

use crate::{Format, GainMode, Reason, ReplayGain, SecretUrl};

/// A stream the server converts while sending it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transcode {
    /// What was asked for.
    pub format: Format,
    /// The `stream` parameter that starts it at a number of seconds, if the
    /// server has one.
    pub offset_param: Option<&'static str>,
}

/// Something to play. `token` is chosen by the caller and echoed in events.
#[derive(Clone, Debug)]
pub struct Track {
    /// Caller-defined identifier of this queue entry.
    pub token: u64,
    /// Where to fetch the audio.
    pub url: SecretUrl,
    /// File extension hint, such as `flac`.
    pub suffix: Option<String>,
    /// Set when `url` asks for a transcoded stream.
    pub transcode: Option<Transcode>,
    /// Length according to the library, for streams that cannot tell.
    pub duration: Option<Duration>,
    /// Loudness figures from the library.
    pub replay_gain: ReplayGain,
}

/// Playback state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayState {
    /// Nothing loaded.
    #[default]
    Stopped,
    /// Waiting for data.
    Loading,
    /// Sound is coming out.
    Playing,
    /// Paused by the user.
    Paused,
}

/// Snapshot of the player, cheap enough to read on every frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerStatus {
    /// Playback state.
    pub state: PlayState,
    /// Token of the audible track.
    pub token: Option<u64>,
    /// Position of the audible track.
    pub position: Duration,
    /// Duration reported by the decoder.
    pub duration: Option<Duration>,
    /// Volume from 0.0 to 1.0.
    pub volume: f32,
    /// Sample rate of the samples returned by [`Player::samples`].
    pub sample_rate: u32,
}

/// Things the player reports.
#[derive(Clone, Debug)]
pub enum PlayerEvent {
    /// A track became audible, by request or by advancing to the prepared one.
    Started(u64),
    /// A track ended and nothing was prepared after it.
    Finished(u64),
    /// A track could not be played. The reason contains no URL.
    Failed(u64, Reason),
}

/// An audio player. Every method returns immediately; the work happens on
/// the player's own threads.
pub trait Player: Send + Sync {
    /// Replaces whatever is playing.
    fn play(&self, track: Track);
    /// Sets the track to play without a gap after the current one.
    fn prepare_next(&self, track: Option<Track>);
    /// Pauses.
    fn pause(&self);
    /// Resumes.
    fn resume(&self);
    /// Stops and unloads.
    fn stop(&self);
    /// Jumps to a position in the current track.
    fn seek(&self, position: Duration);
    /// Sets the volume, clamped to 0.0..=1.0.
    fn set_volume(&self, volume: f32);
    /// Levels the songs by their ReplayGain. It does not change the volume.
    fn set_replaygain(&self, mode: GainMode) {
        let _ = mode;
    }
    /// Current status.
    fn status(&self) -> PlayerStatus;
    /// Fills `out` with the most recent mono samples heard, oldest first,
    /// before volume is applied. Pads with zeros when paused or empty.
    fn samples(&self, out: &mut [f32]);
    /// Waveform of the audible track, growing while it is analysed. `None`
    /// until there is something to draw. Cheap enough to read on every frame.
    fn waveform(&self) -> Option<Arc<Waveform>> {
        None
    }
}

/// Peaks of a whole track, for drawing it as a seek bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waveform {
    /// Token of the track.
    pub token: u64,
    /// Peaks from 0.0 to 1.0, evenly spread over the whole track. The length is
    /// fixed from the start; buckets not analysed yet are 0.0.
    pub peaks: Vec<f32>,
    /// How many of `peaks` are already known, from the beginning.
    pub known: usize,
}
