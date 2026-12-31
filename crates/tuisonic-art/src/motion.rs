//! What drives the animations: smoothed audio, lightning and the beat clock.

use std::time::Duration;

use crate::clock::Clock;
use crate::{Audio, Song};

/// State carried from one frame to the next.
#[derive(Debug, Default)]
pub(crate) struct Motion {
    /// Time of the frame being drawn, in seconds.
    pub(crate) now: f64,
    pub(crate) level: f32,
    pub(crate) bass: f32,
    pub(crate) treble: f32,
    last_beat: Option<f64>,
    /// Beats of the song that plays.
    clock: Clock,
    /// Last lightning.
    pub(crate) flash: Option<f64>,
    /// No lightning, no hops and slow effects.
    pub(crate) calm: bool,
}

impl Motion {
    /// Time that drives the particles.
    pub(crate) fn drift(&self) -> f32 {
        (self.now * if self.calm { 0.4 } else { 1.0 }) as f32
    }

    /// Moves on to `now`. The beats are those of `song`; without one, time is
    /// the position.
    pub(crate) fn update(&mut self, audio: &Audio, song: Option<Song>, now: Duration) {
        let now = now.as_secs_f64();
        if now < self.now {
            *self = Self::default();
        }
        let elapsed = now - self.now;
        let dt = elapsed.min(1.0) as f32;
        self.now = now;
        // Rises fast and falls slowly.
        let follow = |old: &mut f32, new: f32| {
            let new = if new.is_finite() {
                new.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let rate = if new > *old { 18.0 } else { 4.0 };
            *old += (new - *old) * (1.0 - (-rate * dt).exp());
        };
        follow(&mut self.level, audio.level);
        follow(&mut self.bass, audio.bass);
        follow(&mut self.treble, audio.treble);

        let beat = audio.beat && self.last_beat.is_none_or(|last| now - last > 0.15);
        if beat {
            self.last_beat = Some(now);
            let strong = audio.bass >= 0.65 || audio.level >= 0.75;
            if strong && self.flash.is_none_or(|last| now - last >= 3.0) {
                self.flash = Some(now);
            }
        }
        let (entry, position, playing) = song.map_or((None, now, true), |song| {
            (Some(song.entry), song.position.as_secs_f64(), song.playing)
        });
        self.clock.update(entry, position, playing, elapsed, beat);
    }

    /// Time since the last beat, if the music still has them.
    fn since_beat(&self) -> Option<f64> {
        self.last_beat
            .map(|last| self.now - last)
            .filter(|&gap| gap <= 2.0)
    }

    /// Beats of the song so far, with the fraction of the current one. Runs at
    /// 120 bpm until the tempo is known.
    pub(crate) fn beat_position(&self) -> f64 {
        self.clock.beat()
    }

    /// 1.0 on a beat, fading to 0.0.
    pub(crate) fn pulse(&self) -> f32 {
        self.since_beat()
            .map_or(0.0, |gap| (1.0 - gap as f32 / 0.35).max(0.0))
    }
}

#[cfg(test)]
mod tests;
