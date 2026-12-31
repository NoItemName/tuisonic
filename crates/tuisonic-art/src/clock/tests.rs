//! The beat clock: finding the tempo, holding it and coming back to it.

use super::*;

const FRAME: f64 = 0.05;

/// A song with a beat every `period` seconds, played frame by frame.
struct Song {
    clock: Clock,
    at: f64,
    period: f64,
    /// Whether the beat of this number is heard.
    hears: fn(u64) -> bool,
    /// The largest and the smallest advance seen, in beats per frame.
    steps: (f64, f64),
}

impl Song {
    fn new(period: f64, hears: fn(u64) -> bool) -> Self {
        let mut clock = Clock::default();
        clock.update(Some(1), 0.0, true, 0.0, false);
        Self {
            clock,
            at: 0.0,
            period,
            hears,
            steps: (0.0, f64::MAX),
        }
    }

    fn play(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            let number = |at: f64| ((at + 1e-6) / self.period) as u64;
            let before = number(self.at);
            self.at += FRAME;
            let now = number(self.at);
            let heard = now != before && (self.hears)(now);
            let shown = self.clock.beat();
            self.clock.update(Some(1), self.at, true, FRAME, heard);
            let step = self.clock.beat() - shown;
            self.steps = (self.steps.0.max(step), self.steps.1.min(step));
        }
    }

    fn seek(&mut self, to: f64) {
        self.at = to;
        self.clock.update(Some(1), to, true, FRAME, false);
    }

    /// How far from a whole beat the clock is when one sounds.
    fn error(&self) -> f64 {
        // Beats are heard up to a frame late: half of one, on average.
        let since = (self.at - FRAME / 2.0) / self.period;
        let ahead = self.clock.beat() - since;
        (ahead - ahead.round()).abs()
    }
}

#[test]
fn it_runs_at_120_bpm_until_the_tempo_is_known() {
    let mut song = Song::new(0.6, |_| false);
    song.play(3.0);
    assert!((song.clock.beat() - 6.0).abs() < 1e-6);
}

#[test]
fn it_follows_the_tempo_of_the_music() {
    for period in [0.42, 0.5, 0.61, 0.75] {
        let mut song = Song::new(period, |_| true);
        song.play(20.0);
        assert!(song.error() < 0.12, "{period}: {}", song.error());
        let before = song.clock.beat();
        song.play(30.0);
        let beats = song.clock.beat() - before;
        assert!((beats - 30.0 / period).abs() < 0.2, "{period}: {beats}");
    }
}

#[test]
fn missed_beats_do_not_shift_the_count() {
    // One in five is missed, and later a whole stretch without drums.
    let mut song = Song::new(0.5, |n| n % 5 != 3 && !(80..110).contains(&n));
    song.play(20.0);
    let before = song.clock.beat();
    song.play(60.0);
    let beats = song.clock.beat() - before;
    assert!((beats - 120.0).abs() < 0.25, "{beats}");
}

#[test]
fn half_and_double_time_give_the_same_tempo() {
    // Beats every 0.3 s and every 1.2 s are those of a period of 0.6 s.
    for heard in [0.3, 1.2] {
        let mut song = Song::new(heard, |_| true);
        song.play(25.0);
        let before = song.clock.beat();
        song.play(12.0);
        let beats = song.clock.beat() - before;
        assert!((beats - 20.0).abs() < 0.3, "{heard}: {beats}");
    }
}

#[test]
fn beats_out_of_place_are_ignored() {
    let mut song = Song::new(0.5, |_| true);
    song.play(20.0);
    let before = song.clock.beat();
    for i in 0..10 {
        song.play(2.0);
        // One more, anywhere.
        let extra = 0.05 * f64::from(i % 3 + 3);
        song.play(extra);
        song.clock.update(Some(1), song.at, true, 0.0, true);
        song.play(0.5 - extra);
    }
    let beats = song.clock.beat() - before;
    assert!((beats - 50.0).abs() < 0.25, "{beats}");
}

#[test]
fn corrections_are_never_seen_as_jumps() {
    let mut song = Song::new(0.66, |n| n % 7 != 2);
    song.play(60.0);
    let (most, least) = song.steps;
    let usual = FRAME / 0.5;
    assert!(least > 0.0, "it goes back: {least}");
    assert!(most < usual * 1.6, "{most} against {usual}");
}

#[test]
fn a_new_tempo_is_found() {
    let mut song = Song::new(0.5, |_| true);
    song.play(20.0);
    song.period = 0.7;
    song.play(30.0);
    let before = song.clock.beat();
    song.play(14.0);
    let beats = song.clock.beat() - before;
    assert!((beats - 20.0).abs() < 0.3, "{beats}");
}

#[test]
fn a_position_already_heard_has_always_the_same_beat() {
    let mut song = Song::new(0.55, |n| n % 4 != 1);
    song.play(30.0);
    let mark = song.clock.beat();
    song.play(50.0);
    song.seek(30.0);
    let back = song.clock.beat();
    assert!((back - mark).abs() < 0.02, "{back} against {mark}");
    // Heard again, it gives the same once more.
    song.play(10.0);
    song.seek(30.0);
    assert_eq!(song.clock.beat(), back);
    // Ahead of what was heard, the tempo goes on.
    song.seek(200.0);
    assert!((song.clock.beat() - back - 170.0 / 0.55).abs() < 1.5);
}

#[test]
fn a_pause_holds_the_beat() {
    let mut song = Song::new(0.5, |_| true);
    song.play(10.0);
    let held = song.clock.beat();
    for _ in 0..100 {
        song.clock.update(Some(1), song.at, false, FRAME, false);
        assert_eq!(song.clock.beat(), held);
    }
    song.play(FRAME);
    assert!(song.clock.beat() - held < 0.2);
}

#[test]
fn a_jittery_position_is_smoothed() {
    let mut clock = Clock::default();
    clock.update(Some(1), 0.0, true, 0.0, false);
    let mut last = 0.0;
    for i in 1..200 {
        // The player reports its position in steps of 0.2 s.
        let told = (f64::from(i) * FRAME / 0.2).floor() * 0.2;
        clock.update(Some(1), told, true, FRAME, false);
        let step = clock.beat() - last;
        last = clock.beat();
        assert!((0.05..0.15).contains(&step), "{step}");
    }
}

#[test]
fn another_song_starts_again() {
    let mut song = Song::new(0.6, |_| true);
    song.play(20.0);
    song.clock.update(Some(2), 1.0, true, FRAME, false);
    assert_eq!(song.clock.beat(), 2.0);
}

#[test]
fn beats_without_order_have_no_tempo() {
    let mut at = 0.0;
    let mut seed = 7u64;
    let heard: Vec<f64> = (0..24)
        .map(|_| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            at += 0.25 + (seed >> 40) as f64 / (1u64 << 24) as f64;
            at
        })
        .collect();
    assert_eq!(tempo(&heard), None);
    assert_eq!(tempo(&heard[..5]), None);
}
