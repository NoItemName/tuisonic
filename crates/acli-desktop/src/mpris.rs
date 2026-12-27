//! MPRIS backend on top of souvlaki.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};

use souvlaki::{
    MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection,
};

use crate::{MediaCommand, NowPlaying, Status};

const NAME: &str = "airsonic_cli";
const SEEK_STEP: i64 = 10_000_000;

/// Where the state is published.
trait Backend {
    fn set_metadata(&mut self, metadata: MediaMetadata<'_>);
    fn set_playback(&mut self, playback: MediaPlayback);
    fn set_volume(&mut self, volume: f64);
}

impl Backend for souvlaki::MediaControls {
    // Errors only mean the service is gone; there is nothing to do then.
    fn set_metadata(&mut self, metadata: MediaMetadata<'_>) {
        let _ = self.set_metadata(metadata);
    }

    fn set_playback(&mut self, playback: MediaPlayback) {
        let _ = self.set_playback(playback);
    }

    fn set_volume(&mut self, volume: f64) {
        let _ = self.set_volume(volume);
    }
}

/// Remembers what was published, to send only what changed.
struct Publisher<B> {
    inner: B,
    /// A client wrote the volume, so the real one has to be sent back.
    volume_written: Arc<AtomicBool>,
    metadata: Option<(Option<u64>, Option<u64>)>,
    playback: Option<(Option<u64>, Status, u64)>,
    volume: Option<f32>,
}

impl<B: Backend> Publisher<B> {
    fn new(inner: B, volume_written: Arc<AtomicBool>) -> Self {
        Self {
            inner,
            volume_written,
            metadata: None,
            playback: None,
            volume: None,
        }
    }

    fn update(&mut self, now: &NowPlaying<'_>) {
        let metadata = (now.track, now.duration.map(|d| d.as_secs()));
        if self.metadata != Some(metadata) {
            self.metadata = Some(metadata);
            self.inner.set_metadata(MediaMetadata {
                title: now.title,
                artist: now.artist,
                album: now.album,
                // souvlaki panics on a length that does not fit in an i64 of
                // microseconds, and the length comes from the server.
                duration: now
                    .duration
                    .filter(|d| i64::try_from(d.as_micros()).is_ok()),
                cover_url: None,
            });
        }
        // souvlaki serves the last position it was given, so it is refreshed
        // once per second of audio, and at once on any other change.
        let playback = (now.track, now.status, now.position.as_secs());
        if self.playback != Some(playback) {
            self.playback = Some(playback);
            let progress = Some(MediaPosition(now.position));
            self.inner.set_playback(match now.status {
                Status::Playing => MediaPlayback::Playing { progress },
                Status::Paused => MediaPlayback::Paused { progress },
                Status::Stopped => MediaPlayback::Stopped,
            });
        }
        let written = self.volume_written.swap(false, Ordering::AcqRel);
        if written || self.volume != Some(now.volume) {
            self.volume = Some(now.volume);
            // Two decimals, so clients do not see the noise of f32.
            let volume = (f64::from(now.volume) * 100.0).round() / 100.0;
            self.inner.set_volume(volume);
        }
    }
}

/// Handle to the desktop media controls.
pub struct MediaControls(Publisher<souvlaki::MediaControls>);

/// The name to take on the bus, given whether the usual one already has an owner.
fn bus_name(taken: bool, process: u32) -> String {
    if taken {
        format!("{NAME}.instance{process}")
    } else {
        NAME.to_owned()
    }
}

/// The bus name to use, or `None` without a session bus. souvlaki panics on its
/// own thread when it cannot connect or take the name, so check both first.
fn free_name() -> Option<String> {
    let bus = zbus::blocking::Connection::session().ok()?;
    let proxy = zbus::blocking::fdo::DBusProxy::new(&bus).ok()?;
    let full = format!("org.mpris.MediaPlayer2.{NAME}");
    let taken = proxy.name_has_owner(full.as_str().try_into().ok()?).ok()?;
    Some(bus_name(taken, std::process::id()))
}

/// What souvlaki calls, on its own thread, for every request from the desktop.
fn listener(
    volume_written: Arc<AtomicBool>,
    commands: Sender<MediaCommand>,
) -> impl Fn(MediaControlEvent) + Send + 'static {
    move |event| {
        if matches!(event, MediaControlEvent::SetVolume(_)) {
            volume_written.store(true, Ordering::Release);
        }
        if let Some(command) = command(event) {
            let _ = commands.send(command);
        }
    }
}

impl MediaControls {
    /// Registers the player on the session bus; `None` if there is none.
    pub fn start() -> Option<(Self, Receiver<MediaCommand>)> {
        let name = free_name()?;
        let mut inner = souvlaki::MediaControls::new(PlatformConfig {
            dbus_name: &name,
            display_name: "airsonic-cli",
            hwnd: None,
        })
        .ok()?;
        let (commands, receiver) = mpsc::channel();
        let volume_written = Arc::new(AtomicBool::new(false));
        inner
            .attach(listener(Arc::clone(&volume_written), commands))
            .ok()?;
        Some((Self(Publisher::new(inner, volume_written)), receiver))
    }

    /// Publishes whatever changed since the last call.
    pub fn update(&mut self, now: &NowPlaying<'_>) {
        self.0.update(now);
    }
}

fn command(event: MediaControlEvent) -> Option<MediaCommand> {
    let signed = |direction, micros: i64| match direction {
        SeekDirection::Forward => micros,
        SeekDirection::Backward => -micros,
    };
    let micros = |d: Duration| i64::try_from(d.as_micros()).unwrap_or(i64::MAX);
    Some(match event {
        MediaControlEvent::Toggle => MediaCommand::PlayPause,
        MediaControlEvent::Play => MediaCommand::Play,
        MediaControlEvent::Pause => MediaCommand::Pause,
        MediaControlEvent::Stop => MediaCommand::Stop,
        MediaControlEvent::Next => MediaCommand::Next,
        MediaControlEvent::Previous => MediaCommand::Previous,
        MediaControlEvent::Seek(d) => MediaCommand::SeekBy(signed(d, SEEK_STEP)),
        MediaControlEvent::SeekBy(d, by) => MediaCommand::SeekBy(signed(d, micros(by))),
        MediaControlEvent::SetPosition(p) => MediaCommand::SetPosition(p.0),
        MediaControlEvent::SetVolume(v) => MediaCommand::SetVolume(v as f32),
        MediaControlEvent::Quit => MediaCommand::Quit,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
