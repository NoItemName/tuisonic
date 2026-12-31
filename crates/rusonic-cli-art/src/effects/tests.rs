//! Each effect draws something, stays where it belongs and respects the
//! animation level.
//!
//! Geometry: the drawing area is 40×10 cells, so the canvas is 40×20 pixels,
//! exactly the 40×20 scene behind it.

use ratatui::buffer::Buffer;

use crate::tests::{RED, audio, beat, file, frame, pin, png, solid, stage, state, temp};
use crate::{Animation, Audio, Mood, Stage};

const NIGHT: [u8; 4] = [10, 10, 40, 255];
const AREA: (u16, u16) = (40, 10);

/// Writes a 40×20 scene of one colour with the given effects list.
fn night(root: &std::path::Path, name: &str, effects: &str) {
    let dir = root.join("scenes").join(name);
    solid(&dir.join("background.png"), 40, 20, NIGHT);
    file(
        &dir.join("scene.toml"),
        format!("effects = [{effects}]\n").as_bytes(),
    );
}

/// A stage over a folder with a 2×2 figure and one scene per entry.
fn setup(root: &std::path::Path, scenes: &[(&str, &str)]) -> Stage {
    state(root, "dot", "idle", 2, 2, RED);
    for (name, list) in scenes {
        night(root, name, list);
    }
    stage(root)
}

/// Frames at a few instants, so that every effect is seen in some phase.
const TIMES: [f64; 3] = [0.5, 1.7, 3.3];

fn frames(stage: &mut Stage, sound: &Audio) -> Vec<Buffer> {
    TIMES
        .iter()
        .map(|&now| frame(stage, AREA, Mood::Idle, sound, now))
        .collect()
}

#[test]
fn every_effect_changes_the_picture() {
    let root = temp();
    let names = [
        "rain",
        "storm",
        "snow",
        "stars",
        "fireflies",
        "fog",
        "embers",
    ];
    let mut scenes: Vec<(&str, String)> = vec![("plain", String::new())];
    for name in names {
        scenes.push((name, format!("\"{name}\"")));
    }
    let refs: Vec<(&str, &str)> = scenes.iter().map(|(n, l)| (*n, l.as_str())).collect();
    let mut stage = setup(root.path(), &refs);
    let sound = audio(0.5, 0.5);

    pin(&mut stage, "plain", "dot");
    let base = frames(&mut stage, &sound);
    for name in names {
        pin(&mut stage, name, "dot");
        let drawn = frames(&mut stage, &sound);
        let changed = drawn.iter().zip(&base).any(|(a, b)| a != b);
        assert!(changed, "{name} draws nothing");
    }
}

#[test]
fn stars_appear_only_in_the_open_sky() {
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    // Upper half: a sky colour. Lower half: a colour that is not in the sky.
    let colour = |y: u32| {
        if y < 10 {
            [20, 30, 90, 255]
        } else {
            [90, 40, 20, 255]
        }
    };
    let dir = root.path().join("scenes/night");
    png(&dir.join("background.png"), 40, 20, |_, y| colour(y));
    file(&dir.join("scene.toml"), b"effects = [\"stars\"]\n");
    png(
        &root.path().join("scenes/plain/background.png"),
        40,
        20,
        |_, y| colour(y),
    );
    let mut stage = stage(root.path());

    pin(&mut stage, "night", "dot");
    let with_stars = frames(&mut stage, &audio(0.0, 0.0));
    pin(&mut stage, "plain", "dot");
    let without = frames(&mut stage, &audio(0.0, 0.0));

    // Canvas rows 10 to 19 are the lower half, which is cell rows 5 to 9.
    let mut sky_changed = false;
    for (a, b) in with_stars.iter().zip(&without) {
        for y in 5..10u16 {
            for x in 0..40u16 {
                assert_eq!(a[(x, y)], b[(x, y)], "a star in the ground at ({x}, {y})");
            }
        }
        sky_changed |= (0..5u16).any(|y| (0..40u16).any(|x| a[(x, y)] != b[(x, y)]));
    }
    assert!(sky_changed, "stars should show in the sky");
}

#[test]
fn lightning_glows_in_full_for_0_6_seconds_after_a_strong_beat() {
    // Two stages with the same sound: one has a strong beat at 1.0 s, the other
    // does not. Rain is the same in both, so only the lightning differs.
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    night(root.path(), "storm", "\"storm\"");
    let base = audio(0.2, 0.2);
    let mut with = stage(root.path());
    let mut without = Stage::load(Some(root.path()), rusonic_cli_domain::Lang::Es).0;
    pin(&mut with, "storm", "dot");
    pin(&mut without, "storm", "dot");
    frame(&mut with, AREA, Mood::Idle, &base, 0.0);
    frame(&mut without, AREA, Mood::Idle, &base, 0.0);
    frame(&mut with, AREA, Mood::Idle, &beat(0.9, 0.9), 1.0);
    frame(&mut without, AREA, Mood::Idle, &base, 1.0);

    let during_w = frame(&mut with, AREA, Mood::Idle, &base, 1.3);
    let during_wo = frame(&mut without, AREA, Mood::Idle, &base, 1.3);
    assert_ne!(during_w, during_wo, "lightning glows over the sky");

    let after_w = frame(&mut with, AREA, Mood::Idle, &base, 1.7);
    let after_wo = frame(&mut without, AREA, Mood::Idle, &base, 1.7);
    assert_eq!(after_w, after_wo, "the glow is over after 0.6 s");
}

#[test]
fn reduced_and_off_never_draw_lightning() {
    for animation in [Animation::Reduced, Animation::Off] {
        let root = temp();
        state(root.path(), "dot", "idle", 2, 2, RED);
        night(root.path(), "storm", "\"storm\"");
        let base = audio(0.2, 0.2);
        let mut with = stage(root.path());
        let mut without = Stage::load(Some(root.path()), rusonic_cli_domain::Lang::Es).0;
        pin(&mut with, "storm", "dot");
        pin(&mut without, "storm", "dot");
        with.set_animation(animation);
        without.set_animation(animation);
        frame(&mut with, AREA, Mood::Idle, &beat(0.9, 0.9), 1.0);
        frame(&mut without, AREA, Mood::Idle, &base, 1.0);
        let a = frame(&mut with, AREA, Mood::Idle, &base, 1.3);
        let b = frame(&mut without, AREA, Mood::Idle, &base, 1.3);
        assert_eq!(a, b, "{animation:?} must not flash");
        assert_eq!(with.motion.flash, None, "{animation:?} must not flash");
    }
}

#[test]
fn a_wide_sky_gets_the_rare_big_stars_and_snowflakes_without_leaving_their_place() {
    // A wide area has enough particles for the rare big stars (with a cross)
    // and the wide snowflakes. Canvas 300×50: the 40×20 scene sits at row 30,
    // so its lower half is canvas rows 40 to 49.
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    let dir = root.path().join("scenes/night");
    let tone = |y: u32| {
        if y < 10 {
            [20, 30, 90, 255]
        } else {
            [90, 40, 20, 255]
        }
    };
    png(&dir.join("background.png"), 40, 20, |_, y| tone(y));
    file(&dir.join("scene.toml"), b"effects = [\"stars\"]\n");
    png(
        &root.path().join("scenes/plain/background.png"),
        40,
        20,
        |_, y| tone(y),
    );
    png(
        &root.path().join("scenes/flurry/background.png"),
        40,
        20,
        |_, y| tone(y),
    );
    file(
        &root.path().join("scenes/flurry/scene.toml"),
        b"effects = [\"snow\"]\n",
    );
    let wide = (300, 25);
    let mut stage = stage(root.path());

    pin(&mut stage, "plain", "dot");
    let base: Vec<Buffer> = TIMES
        .iter()
        .map(|&now| frame(&mut stage, wide, Mood::Idle, &audio(0.0, 0.0), now))
        .collect();
    pin(&mut stage, "night", "dot");
    let stars: Vec<Buffer> = TIMES
        .iter()
        .map(|&now| frame(&mut stage, wide, Mood::Idle, &audio(0.0, 0.0), now))
        .collect();
    let mut star_pixels = 0;
    for (a, b) in stars.iter().zip(&base) {
        for y in 20..25u16 {
            for x in 0..300u16 {
                assert_eq!(
                    a[(x, y)],
                    b[(x, y)],
                    "a star below the horizon at ({x}, {y})"
                );
            }
        }
        for y in 0..20u16 {
            for x in 0..300u16 {
                star_pixels += usize::from(a[(x, y)] != b[(x, y)]);
            }
        }
    }
    assert!(
        star_pixels > 20,
        "only {star_pixels} star pixels in the sky"
    );

    pin(&mut stage, "flurry", "dot");
    let flakes: Vec<Buffer> = TIMES
        .iter()
        .map(|&now| frame(&mut stage, wide, Mood::Idle, &audio(0.0, 0.0), now))
        .collect();
    let changed: usize = flakes
        .iter()
        .zip(&base)
        .map(|(a, b)| {
            (0..25u16)
                .flat_map(|y| (0..300u16).map(move |x| (x, y)))
                .filter(|&(x, y)| a[(x, y)] != b[(x, y)])
                .count()
        })
        .sum();
    assert!(changed > 0, "snow should show");
}
