//! Choreographies: their validation, their order and what they replace.

use std::path::Path;
use std::time::Duration;

use tuisonic_domain::Lang;

use crate::tests::{BLUE, GREEN, RED, WHITE, audio, file, frame, png, rgb, solid};
use crate::tests::{stage, temp};
use crate::{Mood, Song, Stage, check};

const TOML: &str = "[moves.step]\nbeats = 2\n[moves.turn]\nbeats = 1\n\
    [choreo]\nsteps = [\"step x2\", \"turn\"]\n";

/// A dancer: red idle, green dance, white singing, a `step` of two frames,
/// blue and red, and a white `turn`.
fn dancer(root: &Path, toml: &str) {
    let dir = root.join("sprites/dancer");
    for (name, colour) in [("idle", RED), ("dance", GREEN), ("sing", WHITE)] {
        solid(&dir.join(format!("{name}.png")), 4, 4, colour);
    }
    let halves = |x, _| if x < 4 { BLUE } else { RED };
    png(&dir.join("move-step.png"), 8, 4, halves);
    solid(&dir.join("move-turn.png"), 4, 4, WHITE);
    file(&dir.join("sprite.toml"), toml.as_bytes());
}

fn on_stage(root: &Path) -> Stage {
    // As tall as the canvas, so that nothing is resized.
    solid(&root.join("scenes/open/background.png"), 8, 8, [0, 0, 0, 0]);
    let mut stage = stage(root);
    stage.select(crate::Kind::Scene, Some("open"));
    stage.select(crate::Kind::Character, Some("dancer"));
    stage
}

/// The colour of the dancer at a beat of a song at 120 bpm.
fn colour(stage: &mut Stage, mood: Mood, now: f64, beat: f64, playing: bool) -> [u8; 3] {
    stage.follow(Some(Song {
        entry: 1,
        position: Duration::from_secs_f64(beat / 2.0),
        playing,
    }));
    let buf = frame(stage, (8, 4), mood, &audio(0.0, 0.0), now);
    rgb(&buf, 3, 2)
}

const STEP: [[u8; 3]; 2] = [[0, 0, 255], [255, 0, 0]];

fn turn() -> [u8; 3] {
    [WHITE[0], WHITE[1], WHITE[2]]
}

#[test]
fn the_moves_go_in_order_and_start_again() {
    let root = temp();
    dancer(root.path(), TOML);
    let mut stage = on_stage(root.path());
    let routine = [STEP[0], STEP[1], STEP[0], STEP[1], turn()];
    for beat in 0..15 {
        let now = f64::from(beat) + 0.1;
        let shown = colour(&mut stage, Mood::Dance, now / 2.0, now, true);
        assert_eq!(shown, routine[beat as usize % 5], "beat {beat}");
    }
}

#[test]
fn a_pause_holds_the_step_and_a_seek_goes_to_its_own() {
    let root = temp();
    dancer(root.path(), TOML);
    let mut stage = on_stage(root.path());
    assert_eq!(colour(&mut stage, Mood::Dance, 0.0, 4.5, true), turn());
    // A minute goes by, but not in the song.
    assert_eq!(colour(&mut stage, Mood::Dance, 60.0, 4.5, false), turn());
    assert_eq!(colour(&mut stage, Mood::Dance, 60.0, 21.5, true), STEP[1]);
    assert_eq!(colour(&mut stage, Mood::Dance, 60.1, 4.5, true), turn());
}

#[test]
fn it_replaces_dancing_and_singing_but_no_other_state() {
    let root = temp();
    dancer(root.path(), TOML);
    let mut stage = on_stage(root.path());
    for mood in [Mood::Dance, Mood::Sing, Mood::Happy] {
        assert_eq!(colour(&mut stage, mood, 0.0, 0.5, true), STEP[0]);
    }
    for mood in [Mood::Idle, Mood::Sleep, Mood::Search] {
        assert_eq!(colour(&mut stage, mood, 0.0, 0.5, true), [255, 0, 0]);
    }
}

#[test]
fn a_mistake_is_told_and_leaves_the_plain_dance() {
    let moves = "[moves.step]\nbeats = 2\n[moves.turn]\n";
    let steps = |steps: &str| format!("{moves}[choreo]\nsteps = [{steps}]\n");
    let many = vec!["\"turn\""; 257].join(",");
    let cases = [
        (moves.to_owned(), "falta [choreo]"),
        (steps(""), "no tiene pasos"),
        (steps("\"jump\""), "\"jump\" no está en [moves]"),
        (steps("\"step 4\""), "\"step 4\""),
        (steps("\"step x0\""), "de x1 a x64"),
        (steps("\"step x65\""), "de x1 a x64"),
        (steps("\"step x2 turn\""), "se escribe"),
        (steps("\" \""), "se escribe"),
        (steps(&many), "más de 256"),
        (TOML.replace("beats = 2", "beats = 0"), "beats va de 1 a 64"),
        (
            TOML.replace("beats = 1", "beats = 65"),
            "beats va de 1 a 64",
        ),
        (
            format!("{TOML}[moves.\"../x\"]\n"),
            "solo letras minúsculas",
        ),
        (format!("{TOML}[moves.spin]\n"), "falta move-spin.png"),
    ];
    for (toml, why) in cases {
        let root = temp();
        dancer(root.path(), &toml);
        let found = check(root.path(), Lang::Es);
        assert_eq!(found.warnings.len(), 1, "{toml}: {:?}", found.warnings);
        assert!(found.warnings[0].contains(why), "{:?}", found.warnings);
        assert!(found.warnings[0].contains("sprite.toml"));
        assert_eq!(found.entries.len(), 1, "the character still loads");
        let mut stage = on_stage(root.path());
        assert_eq!(
            colour(&mut stage, Mood::Dance, 0.0, 0.5, true),
            [GREEN[0], GREEN[1], GREEN[2]]
        );
    }
}

#[test]
fn the_strips_of_the_moves_are_checked_too() {
    let root = temp();
    dancer(root.path(), TOML);
    let dir = root.path().join("sprites/dancer");
    solid(&dir.join("move-old.png"), 4, 4, RED);
    let warnings = check(root.path(), Lang::Es).warnings;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("move-old.png: no está en [moves]"));

    std::fs::remove_file(dir.join("move-old.png")).unwrap();
    solid(&dir.join("move-turn.png"), 6, 6, RED);
    let warnings = check(root.path(), Lang::Es).warnings;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("move-turn.png"), "{warnings:?}");
}

#[test]
fn the_moves_share_a_limit_of_memory() {
    let root = temp();
    let dir = root.path().join("sprites/dancer");
    solid(&dir.join("idle.png"), 256, 256, RED);
    let mut toml = String::from("[choreo]\nsteps = [\"a\"]\n");
    for name in ["a", "b", "c"] {
        solid(
            &dir.join(format!("move-{name}.png")),
            256 * 32,
            256,
            [1, 2, 3, 255],
        );
        toml += &format!("[moves.{name}]\n");
    }
    file(&dir.join("sprite.toml"), toml.as_bytes());
    let warnings = check(root.path(), Lang::Es).warnings;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("más de 16 MB"), "{warnings:?}");
}
