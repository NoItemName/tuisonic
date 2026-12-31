//! Audio decoding, output and analysis for playback.

mod convert;
mod dec;
mod deck;
mod device;
mod engine;
mod http;
mod output;
#[cfg(test)]
mod tests;
mod transcoded;
mod wave;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rusonic_cli_domain::{
    GainMode, Lang, PlayState, Player, PlayerEvent, PlayerStatus, Reason, Track, Waveform,
};

use crate::engine::Command;
use crate::output::{Backend, Controls};

/// Every time limit of the player, so that tests can shrink them.
#[derive(Clone, Copy)]
struct Tuning {
    /// Longest a connection attempt may take.
    connect: Duration,
    /// Longest a single request or read may stall.
    stall: Duration,
    /// How long without download progress before giving up.
    patience: Duration,
    /// First pause between two attempts; it doubles up to `backoff_max`.
    backoff: Duration,
    backoff_max: Duration,
    /// Data this many bytes ahead of the download is waited for, not requested.
    skip: u64,
    /// How long the device may skip callbacks while playing before it is reopened.
    silence: Duration,
    /// A device lost again within this time is given up on.
    reopen_window: Duration,
    /// How long before the end the prepared track starts loading.
    preload: Duration,
    /// Shortest time between two publications of a growing waveform.
    wave_every: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            stall: Duration::from_secs(10),
            patience: Duration::from_secs(30),
            backoff: Duration::from_millis(500),
            backoff_max: Duration::from_secs(5),
            skip: 256 * 1024,
            silence: Duration::from_secs(2),
            reopen_window: Duration::from_secs(5),
            preload: Duration::from_secs(8),
            wave_every: Duration::from_millis(100),
        }
    }
}

/// Why the player could not be created.
#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    /// No usable audio output.
    #[error("audio output: {0}")]
    Output(Reason),
    /// The HTTP client could not be built.
    #[error("http client: {0}")]
    Http(String),
    /// The player thread could not be started.
    #[error("cannot start the player thread: {0}")]
    Thread(String),
}

impl PlayerError {
    /// The message for the user in `lang`. In English it is the `Display` text.
    pub fn message(&self, lang: Lang) -> String {
        match lang {
            Lang::En => self.to_string(),
            Lang::Es => match self {
                Self::Output(why) => format!("salida de audio: {}", why.message(lang)),
                Self::Http(why) => format!("cliente HTTP: {why}"),
                Self::Thread(why) => {
                    format!("no se pudo iniciar el hilo del reproductor: {why}")
                }
            },
        }
    }
}

/// A [`Player`] that decodes in-process and plays on the default output device.
pub struct NativePlayer {
    commands: Sender<Command>,
    controls: Arc<Controls>,
    status: Arc<Mutex<PlayerStatus>>,
    ahead: engine::Ahead,
    /// Seeks asked for so far.
    seeks: AtomicU64,
    wave: wave::Shown,
    thread: Option<JoinHandle<()>>,
}

impl NativePlayer {
    /// Opens the output device and starts the player threads.
    pub fn new() -> Result<(Self, Receiver<PlayerEvent>), PlayerError> {
        Self::start(Box::new(device::Cpal), Tuning::default())
    }

    fn start(
        backend: Box<dyn Backend>,
        tuning: Tuning,
    ) -> Result<(Self, Receiver<PlayerEvent>), PlayerError> {
        const VOLUME: f32 = 0.8;
        let (commands, command_rx) = channel();
        let (events, event_rx) = channel();
        let (ready, opened) = channel();
        let controls = Arc::new(Controls::new(VOLUME));
        let status = Arc::new(Mutex::new(PlayerStatus::default()));
        let ahead = engine::Ahead::default();
        let wave = wave::Shown::default();
        let setup = engine::Setup {
            controls: controls.clone(),
            status: status.clone(),
            ahead: ahead.clone(),
            wave: wave.clone(),
            events,
            backend,
            tuning,
        };
        let thread = thread::Builder::new()
            .name("rusonic-cli-player".into())
            .spawn(move || engine::run(&command_rx, setup, &ready))
            .map_err(|e| PlayerError::Thread(e.to_string()))?;
        opened
            .recv()
            .map_err(|e| PlayerError::Thread(e.to_string()))??;
        Ok((
            Self {
                commands,
                controls,
                status,
                ahead,
                seeks: AtomicU64::new(0),
                wave,
                thread: Some(thread),
            },
            event_rx,
        ))
    }

    fn send(&self, command: Command) {
        // The engine only disappears on drop.
        let _ = self.commands.send(command);
    }

    fn ahead(&self) -> MutexGuard<'_, Option<(u64, Duration)>> {
        self.ahead.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for NativePlayer {
    fn drop(&mut self) {
        self.send(Command::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Player for NativePlayer {
    fn play(&self, track: Track) {
        *self.ahead() = None;
        // Unpausing must not let the old track out before the engine gets here.
        self.controls.flush.fetch_add(1, Ordering::AcqRel);
        self.controls.paused.store(false, Ordering::Release);
        self.send(Command::Play(track));
    }

    fn prepare_next(&self, track: Option<Track>) {
        self.send(Command::Prepare(track));
    }

    fn pause(&self) {
        self.controls.paused.store(true, Ordering::Relaxed);
    }

    fn resume(&self) {
        self.controls.paused.store(false, Ordering::Relaxed);
    }

    fn stop(&self) {
        *self.ahead() = None;
        self.send(Command::Stop);
    }

    fn seek(&self, position: Duration) {
        let number = self.seeks.fetch_add(1, Ordering::Relaxed) + 1;
        // The status tells the new position from now on, so that a seek worked
        // out from it, as when a key is held down, starts from the last one.
        *self.ahead() = Some((number, position));
        self.send(Command::Seek(number, position));
    }

    fn set_replaygain(&self, mode: GainMode) {
        self.send(Command::ReplayGain(mode));
    }

    fn set_volume(&self, volume: f32) {
        let v = if volume.is_nan() {
            0.0
        } else {
            volume.clamp(0.0, 1.0)
        };
        self.controls.volume.store(v.to_bits(), Ordering::Relaxed);
    }

    fn status(&self) -> PlayerStatus {
        let published = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        let mut status = *published;
        if let (Some(_), Some((_, position))) = (status.token, *self.ahead()) {
            status.position = status.duration.map_or(position, |d| position.min(d));
        }
        status.volume = self.controls.volume();
        status
    }

    fn waveform(&self) -> Option<Arc<Waveform>> {
        self.wave
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn samples(&self, out: &mut [f32]) {
        match self.status().state {
            PlayState::Playing | PlayState::Loading
                if !self.controls.paused.load(Ordering::Relaxed) =>
            {
                self.controls.read_tap(out);
            }
            _ => out.fill(0.0),
        }
    }
}
