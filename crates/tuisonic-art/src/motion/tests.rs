//! Smoothing, the beats and the lightning limit.

use std::time::Duration;

use super::*;

fn at(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds)
}

fn sound(level: f32, bass: f32, beat: bool) -> Audio {
    Audio {
        level,
        bass,
        treble: 0.0,
        beat,
    }
}

#[test]
fn levels_rise_fast_and_fall_slowly() {
    let mut motion = Motion::default();
    motion.update(&sound(1.0, 0.0, false), None, at(0.1));
    let up = motion.level;
    assert!(up > 0.8, "rise {up}");
    motion.update(&sound(0.0, 0.0, false), None, at(0.2));
    let down = motion.level;
    assert!(down > 0.5 && down < up, "fall {down} from {up}");
}

#[test]
fn bad_levels_count_as_silence() {
    let mut motion = Motion::default();
    motion.update(&sound(f32::NAN, f32::INFINITY, false), None, at(0.5));
    assert_eq!(motion.level, 0.0);
    assert_eq!(motion.bass, 0.0);
}

#[test]
fn a_long_gap_moves_at_most_one_second_of_smoothing() {
    let mut motion = Motion::default();
    motion.update(&sound(1.0, 1.0, false), None, at(60.0));
    assert!(motion.level > 0.99);
}

#[test]
fn time_going_backwards_restarts_the_motion() {
    let mut motion = Motion::default();
    motion.update(&sound(1.0, 1.0, true), None, at(5.0));
    assert!(motion.flash.is_some());
    motion.update(&sound(0.0, 0.0, false), None, at(1.0));
    assert_eq!(motion.now, 1.0);
    assert_eq!(motion.flash, None);
    assert_eq!(motion.level, 0.0);
}

#[test]
fn beats_closer_than_0_15_seconds_are_one_beat() {
    let mut motion = Motion::default();
    motion.update(&sound(0.0, 0.0, true), None, at(1.0));
    motion.update(&sound(0.0, 0.0, true), None, at(1.1));
    assert_eq!(motion.last_beat, Some(1.0));
    motion.update(&sound(0.0, 0.0, true), None, at(1.2));
    assert_eq!(motion.last_beat, Some(1.2));
}

#[test]
fn the_beats_go_by_the_position_in_the_song() {
    let mut motion = Motion::default();
    let song = |position, playing| {
        Some(Song {
            entry: 7,
            position: at(position),
            playing,
        })
    };
    let silent = sound(0.0, 0.0, false);
    motion.update(&silent, song(10.0, true), at(3.0));
    assert_eq!(motion.beat_position(), 20.0);
    motion.update(&silent, song(10.25, true), at(3.25));
    assert_eq!(motion.beat_position(), 20.5);
    motion.update(&silent, song(10.25, false), at(9.0));
    assert_eq!(motion.beat_position(), 20.5, "paused");
    motion.update(&silent, song(4.0, true), at(9.1));
    assert_eq!(motion.beat_position(), 8.0, "after a seek");
}

#[test]
fn without_beats_the_position_runs_at_120_bpm() {
    let mut motion = Motion::default();
    motion.update(&sound(0.0, 0.0, false), None, at(3.0));
    assert_eq!(motion.beat_position(), 6.0);
}

#[test]
fn a_beat_old_enough_is_forgotten() {
    let mut motion = Motion::default();
    motion.update(&sound(0.0, 0.0, true), None, at(1.0));
    motion.update(&sound(0.0, 0.0, false), None, at(3.5));
    assert!(motion.since_beat().is_none());
    assert_eq!(motion.pulse(), 0.0);
}

#[test]
fn the_pulse_starts_at_one_and_fades_within_0_35_seconds() {
    let mut motion = Motion::default();
    motion.update(&sound(0.0, 0.0, true), None, at(1.0));
    assert_eq!(motion.pulse(), 1.0);
    motion.update(&sound(0.0, 0.0, false), None, at(1.175));
    assert!((motion.pulse() - 0.5).abs() < 1e-3);
    motion.update(&sound(0.0, 0.0, false), None, at(1.4));
    assert_eq!(motion.pulse(), 0.0);
}

#[test]
fn only_strong_beats_start_lightning() {
    let mut motion = Motion::default();
    motion.update(&sound(0.3, 0.3, true), None, at(1.0));
    assert_eq!(motion.flash, None);
    motion.update(&sound(0.9, 0.1, true), None, at(2.0));
    assert_eq!(motion.flash, Some(2.0));
    motion.update(&sound(0.1, 0.9, true), None, at(2.5));
    assert_eq!(motion.flash, Some(2.0), "within three seconds");
    motion.update(&sound(0.1, 0.9, true), None, at(5.0));
    assert_eq!(motion.flash, Some(5.0));
}

#[test]
fn calm_slows_the_drift_of_particles() {
    let mut motion = Motion::default();
    motion.update(&sound(0.0, 0.0, false), None, at(10.0));
    assert_eq!(motion.drift(), 10.0);
    motion.calm = true;
    assert!((motion.drift() - 4.0).abs() < 1e-4);
}
