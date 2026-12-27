//! Smoothed audio and the beat clock that drive the animations.

use std::time::Duration;

use crate::Audio;

/// State carried from one frame to the next.
#[derive(Debug)]
pub(crate) struct Motion {
    /// Time of the frame being drawn, in seconds.
    pub(crate) now: f64,
    pub(crate) level: f32,
    pub(crate) bass: f32,
    pub(crate) treble: f32,
    last_beat: Option<f64>,
    interval: f64,
    beats: u64,
    /// Last lightning.
    pub(crate) flash: Option<f64>,
    /// No lightning, no hops and slow effects.
    pub(crate) calm: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            now: 0.0,
            level: 0.0,
            bass: 0.0,
            treble: 0.0,
            last_beat: None,
            interval: 0.5,
            beats: 0,
            flash: None,
            calm: false,
        }
    }
}

impl Motion {
    /// Time that drives the particles.
    pub(crate) fn drift(&self) -> f32 {
        (self.now * if self.calm { 0.4 } else { 1.0 }) as f32
    }

    pub(crate) fn update(&mut self, audio: &Audio, now: Duration) {
        let now = now.as_secs_f64();
        if now < self.now {
            *self = Self::default();
        }
        let dt = (now - self.now).min(1.0) as f32;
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

        if audio.beat && self.last_beat.is_none_or(|last| now - last > 0.15) {
            if let Some(gap) = self.last_beat.map(|last| now - last)
                && (0.25..=1.5).contains(&gap)
            {
                self.interval = gap;
            }
            self.last_beat = Some(now);
            self.beats += 1;
            let strong = audio.bass >= 0.65 || audio.level >= 0.75;
            if strong && self.flash.is_none_or(|last| now - last >= 3.0) {
                self.flash = Some(now);
            }
        }
    }

    /// Time since the last beat, if the music still has them.
    fn since_beat(&self) -> Option<f64> {
        self.last_beat
            .map(|last| self.now - last)
            .filter(|&gap| gap <= 2.0)
    }

    /// Beats elapsed, with the fraction of the current one. Runs at 120 bpm
    /// when there are no beats.
    pub(crate) fn beat_position(&self) -> f64 {
        match self.since_beat() {
            Some(gap) => self.beats as f64 + (gap / self.interval).min(0.999),
            None => self.now * 2.0,
        }
    }

    /// 1.0 on a beat, fading to 0.0.
    pub(crate) fn pulse(&self) -> f32 {
        self.since_beat()
            .map_or(0.0, |gap| (1.0 - gap as f32 / 0.35).max(0.0))
    }
}

#[cfg(test)]
mod tests;
