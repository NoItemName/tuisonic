//! MPRIS backend on top of souvlaki.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};

use souvlaki::{
    MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection,
};

use crate::{MediaCommand, NowPlaying, Status};

const NAME: &str = "airsonic_cli";
const SEEK_STEP: i64 = 10_000_000;

/// Handle to the desktop media controls.
pub struct MediaControls {
    inner: souvlaki::MediaControls,
    /// A client wrote the volume, so the real one has to be sent back.
    volume_written: Arc<AtomicBool>,
    metadata: Option<(Option<u64>, Option<u64>)>,
    playback: Option<(Option<u64>, Status, u64)>,
    volume: Option<f32>,
}

/// The bus name to use, or `None` without a session bus. souvlaki panics on its
/// own thread when it cannot connect or take the name, so check both first.
fn free_name() -> Option<String> {
    let bus = zbus::blocking::Connection::session().ok()?;
    let proxy = zbus::blocking::fdo::DBusProxy::new(&bus).ok()?;
    let full = format!("org.mpris.MediaPlayer2.{NAME}");
    let taken = proxy.name_has_owner(full.as_str().try_into().ok()?).ok()?;
    Some(if taken {
        format!("{NAME}.instance{}", std::process::id())
    } else {
        NAME.to_owned()
    })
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
        let written = Arc::clone(&volume_written);
        inner
            .attach(move |event| {
                if matches!(event, MediaControlEvent::SetVolume(_)) {
                    written.store(true, Ordering::Release);
                }
                if let Some(command) = command(event) {
                    let _ = commands.send(command);
                }
            })
            .ok()?;
        let controls = Self {
            inner,
            volume_written,
            metadata: None,
            playback: None,
            volume: None,
        };
        Some((controls, receiver))
    }

    /// Publishes whatever changed since the last call.
    pub fn update(&mut self, now: &NowPlaying<'_>) {
        // Errors only mean the service is gone; there is nothing to do then.
        let metadata = (now.track, now.duration.map(|d| d.as_secs()));
        if self.metadata != Some(metadata) {
            self.metadata = Some(metadata);
            let _ = self.inner.set_metadata(MediaMetadata {
                title: now.title,
                artist: now.artist,
                album: now.album,
                duration: now.duration,
                cover_url: None,
            });
        }
        // souvlaki serves the last position it was given, so it is refreshed
        // once per second of audio, and at once on any other change.
        let playback = (now.track, now.status, now.position.as_secs());
        if self.playback != Some(playback) {
            self.playback = Some(playback);
            let progress = Some(MediaPosition(now.position));
            let _ = self.inner.set_playback(match now.status {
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
            let _ = self.inner.set_volume(volume);
        }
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
