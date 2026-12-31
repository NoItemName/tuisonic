//! Which beat of the song it is, from the position in the song.
//!
//! The beats heard give the tempo. What they say is kept as a map from
//! positions to beats, so that going back to a place already heard gives the
//! same beat, whatever was missed or heard twice since.

use std::collections::VecDeque;
use std::f64::consts::TAU;

/// Seconds between beats while the tempo is not known: 120 bpm.
const PERIOD: f64 = 0.5;
/// The shortest period looked for; the longest is twice as much. In a single
/// octave a tempo has one reading, never also its half or its double.
const SHORTEST: f64 = 0.4;
/// Periods tried in that octave.
const TRIED: i32 = 140;
/// The beats used to find the tempo: how many, and how old, in seconds.
const HEARD: usize = 24;
const AGE: f64 = 15.0;
/// The newest ones, which tell whether the tempo changed.
const RECENT: usize = 12;
/// A larger difference with the expected position, in seconds, is a seek.
const SEEK: f64 = 0.35;
/// Places kept in the map, enough for more than two hours.
const PLACES: usize = 20_000;

/// A place of the map: from here on, one beat every `period` seconds.
#[derive(Clone, Copy, Debug)]
struct Place {
    at: f64,
    beat: f64,
    period: f64,
    /// Fraction of a beat to gain, or lose, along the first one.
    push: f64,
}

impl Place {
    fn beat_at(&self, position: f64) -> f64 {
        let beats = (position - self.at) / self.period;
        self.beat + beats + self.push * beats.clamp(0.0, 1.0)
    }
}

/// The beat clock of one song.
#[derive(Debug, Default)]
pub(crate) struct Clock {
    song: Option<u64>,
    /// Position in the song, in seconds, without the jitter of the player.
    position: f64,
    /// Sorted by position; empty until the tempo is known.
    map: Vec<Place>,
    /// Beats between what is shown and what the map says. It fades, so that a
    /// correction is never seen as a jump.
    lag: f64,
    /// Positions of the last beats heard.
    heard: VecDeque<f64>,
    /// Whether each of the last ones was where the map says.
    fits: VecDeque<bool>,
}

impl Clock {
    /// Moves on `elapsed` seconds, to `position` in `song`. `heard` says that a
    /// beat sounds now.
    pub(crate) fn update(
        &mut self,
        song: Option<u64>,
        position: f64,
        playing: bool,
        elapsed: f64,
        heard: bool,
    ) {
        if song != self.song {
            *self = Self {
                song,
                position,
                ..Self::default()
            };
            return;
        }
        let expected = self.position + if playing { elapsed } else { 0.0 };
        if (position - expected).abs() > SEEK {
            self.position = position;
            self.lag = 0.0;
            self.heard.clear();
            self.fits.clear();
            return;
        }
        if !playing {
            return;
        }
        if elapsed > 0.0 {
            self.advance(expected + (position - expected) * 0.1);
        }
        if heard {
            self.hear();
        }
    }

    /// Beats since the start of the song, with the fraction of the current one.
    pub(crate) fn beat(&self) -> f64 {
        self.beat_at(self.position) + self.lag
    }

    fn beat_at(&self, position: f64) -> f64 {
        match self.map.get(self.after(position).saturating_sub(1)) {
            Some(place) => place.beat_at(position),
            None => position / PERIOD,
        }
    }

    /// Index of the first place after `position`.
    fn after(&self, position: f64) -> usize {
        self.map.partition_point(|p| p.at <= position)
    }

    fn advance(&mut self, to: f64) {
        let from = self.position;
        let to = to.max(from);
        let before = self.beat_at(from);
        // Places learnt in different visits may disagree where they meet.
        for i in self.after(from).max(1)..self.after(to) {
            let place = self.map[i];
            self.lag += self.map[i - 1].beat_at(place.at) - place.beat;
        }
        self.position = to;
        let fade = (self.beat_at(to) - before).abs() * 0.25;
        self.lag -= self.lag.clamp(-fade, fade);
    }

    /// Learns from a beat heard at the current position.
    fn hear(&mut self) {
        let at = self.position;
        self.heard.push_back(at);
        while self.heard.len() > HEARD || self.heard.front().is_some_and(|f| at - f > AGE) {
            self.heard.pop_front();
        }
        let next = self.after(at);
        // What was learnt here before stays.
        let known = self.map.get(next).is_some_and(|p| p.at - at < 3.0);
        if known || self.map.len() >= PLACES {
            return;
        }
        let Some(place) = next.checked_sub(1).and_then(|i| self.map.get(i)).copied() else {
            self.find();
            return;
        };
        let beat = place.beat_at(at);
        let error = beat.round() - beat;
        let fits = error.abs() < 0.15;
        if error.abs() > 0.35 && self.fits.back() == Some(&true) {
            // Half a beat after another one: music does that.
            return;
        }
        self.fits.push_back(fits);
        if self.fits.len() > RECENT {
            self.fits.pop_front();
            // By chance alone, three in ten would fit.
            if self.fits.iter().filter(|f| **f).count() * 2 <= RECENT && self.find() {
                return;
            }
        }
        if fits && at - place.at >= place.period * 0.5 {
            let period = place.period * (1.0 - 0.03 * error);
            self.map.insert(
                next,
                Place {
                    at,
                    beat,
                    period: period.clamp(SHORTEST * 0.8, SHORTEST * 2.5),
                    push: error * 0.25,
                },
            );
        }
    }

    /// Starts following the tempo of the last beats, if they have a clear one;
    /// returns whether they do. The count goes on from the nearest beat.
    fn find(&mut self) -> bool {
        let at = self.position;
        let heard = self.heard.make_contiguous();
        // After a change of tempo, only the newest ones agree.
        let recent = &heard[heard.len().saturating_sub(RECENT)..];
        let Some((period, phase)) = tempo(heard).or_else(|| tempo(recent)) else {
            return false;
        };
        let shown = self.beat();
        let beat = (at - phase) / period;
        let beat = beat + (shown - beat).round();
        let place = Place {
            at,
            beat,
            period,
            push: 0.0,
        };
        self.map.insert(self.after(at), place);
        self.lag = shown - beat;
        self.fits.clear();
        true
    }
}

/// The period of some beats and the position of one of them. Missing beats and
/// a few out of place do no harm; `None` if there is no clear tempo.
fn tempo(heard: &[f64]) -> Option<(f64, f64)> {
    let last = *heard.last()?;
    let count = heard.len() as f64;
    if heard.len() < 8 {
        return None;
    }
    // How much the beats agree on a period, from 0 to 1, and on what phase.
    let agree = |period: f64| {
        let (x, y) = heard.iter().fold((0.0, 0.0), |(x, y), at| {
            let turn = (at - last) / period * TAU;
            (x + turn.cos(), y + turn.sin())
        });
        (f64::hypot(x, y) / count, y.atan2(x) / TAU * period)
    };
    let mut best = (0.0, 0.0, 0.0, 0.0);
    for i in 0..TRIED {
        let period = SHORTEST * 2f64.powf(f64::from(i) / f64::from(TRIED));
        let (whole, phase) = agree(period);
        // Music that also marks the half beats agrees on half the period.
        let (half, half_phase) = agree(period / 2.0);
        let (score, sure, phase) = if whole >= half * 0.9 {
            (whole, whole, phase)
        } else {
            // Of the two halves, the one with more beats.
            let turns = ((phase - half_phase) / (period / 2.0)).round();
            (half * 0.9, half, half_phase + turns * period / 2.0)
        };
        // Beats far apart fit several periods: the most usual one wins.
        let score = score * (1.0 - 0.05 * (period / 0.55).log2().abs());
        if score > best.0 {
            best = (score, sure, period, phase);
        }
    }
    let (_, sure, period, phase) = best;
    // The fewer the beats, the more they may agree by chance.
    (sure >= 0.6 && count * sure * sure >= 6.5).then_some((period, last + phase))
}

#[cfg(test)]
mod tests;
