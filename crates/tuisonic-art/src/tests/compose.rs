//! The stage as a picture: one pixel grid for everything on it.

use super::*;
use crate::Picture;

const CELL: (u32, u32) = (10, 20);

fn compose(stage: &mut Stage, (w, h): (u16, u16), mood: Mood, now: f64) -> Picture<'_> {
    let area = Rect::new(3, 2, w, h);
    let now = Duration::from_secs_f64(now);
    stage.compose(area, area, CELL, mood, &audio(0.0, 0.0), now)
}

/// A colour of its own for every pixel, so that any change shows.
fn unique(x: u32, y: u32) -> [u8; 4] {
    [x as u8, y as u8, 77, 255]
}

#[test]
fn the_scene_keeps_every_pixel_at_the_largest_factor_that_suits() {
    let root = temp();
    let path = root.path().join("scenes/s/background.png");
    png(&path, 160, 90, unique);
    let mut stage = stage(root.path());
    stage.select(Kind::Scene, Some("s"));
    // 960×540 is six times the scene.
    let picture = compose(&mut stage, (96, 27), Mood::Idle, 0.0);
    assert_eq!((picture.width, picture.height, picture.scale), (160, 90, 6));
    for (i, p) in picture.pixels.iter().enumerate() {
        assert_eq!(*p, unique(i as u32 % 160, i as u32 / 160));
    }
}

#[test]
fn character_and_scene_share_the_grid() {
    let root = temp();
    solid(&root.path().join("scenes/s/background.png"), 160, 90, BLUE);
    file(&root.path().join("scenes/s/scene.toml"), b"ground = 79\n");
    png(&root.path().join("sprites/cat/idle.png"), 32, 32, unique);
    let mut stage = stage(root.path());
    pin(&mut stage, "s", "cat");
    let picture = compose(&mut stage, (96, 27), Mood::Idle, 0.0);
    assert_eq!(picture.scale, 6);
    // Centred, with its feet on row 79.
    for (x, y) in (0..32).flat_map(|y| (0..32).map(move |x| (x, y))) {
        let at = ((y + 48) * picture.width + x + 64) as usize;
        assert_eq!(picture.pixels[at], unique(x, y));
    }
}

#[test]
fn a_detailed_character_is_shown_whole_with_the_scene_in_whole_blocks() {
    let root = temp();
    let path = root.path().join("scenes/s/background.png");
    png(&path, 160, 90, unique);
    file(&root.path().join("scenes/s/scene.toml"), b"ground = 79\n");
    solid(&root.path().join("sprites/big/idle.png"), 200, 200, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "s", "big");
    let picture = compose(&mut stage, (96, 27), Mood::Idle, 0.0);
    // 540 rows hold it twice as large; the scene's pixels are three of those.
    let size = (picture.scale, picture.width, picture.height);
    assert_eq!(size, (2, 480, 270));
    let red = picture.pixels.iter().filter(|p| **p == RED).count();
    assert_eq!(red, 200 * 200, "nothing cut and nothing resampled");
    for (i, p) in picture.pixels.iter().enumerate() {
        let (x, y) = (i as u32 % 480 / 3, i as u32 / 480 / 3);
        assert!(*p == RED || *p == unique(x, y));
    }
}

#[test]
fn only_a_character_larger_than_the_screen_is_reduced() {
    let root = temp();
    clear_scene(root.path(), "s", "");
    solid(&root.path().join("sprites/big/idle.png"), 200, 200, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "s", "big");
    let picture = compose(&mut stage, (20, 10), Mood::Idle, 0.0);
    let size = (picture.scale, picture.width, picture.height);
    assert_eq!(size, (1, 200, 200));
    assert!(picture.pixels.iter().all(|p| *p == RED));
    let picture = compose(&mut stage, (20, 5), Mood::Idle, 0.0);
    let red = picture.pixels.iter().filter(|p| **p == RED).count();
    assert_eq!(red, 100 * 100);
}

#[test]
fn a_scene_larger_than_the_screen_is_reduced_to_cover_it() {
    let root = temp();
    let path = root.path().join("scenes/s/background.png");
    solid(&path, 640, 360, RED);
    let mut stage = stage(root.path());
    stage.select(Kind::Scene, Some("s"));
    let picture = compose(&mut stage, (30, 5), Mood::Idle, 0.0);
    let size = (picture.scale, picture.width, picture.height);
    assert_eq!(size, (1, 300, 100));
    assert!(picture.pixels.iter().all(|p| *p == RED));
}

#[test]
fn effects_are_drawn_in_pixels_of_the_scene() {
    let root = temp();
    let path = root.path().join("scenes/s/background.png");
    solid(&path, 160, 90, BLUE);
    file(
        &root.path().join("scenes/s/scene.toml"),
        b"effects = [\"snow\"]\nground = 79\n",
    );
    // So detailed that the scene goes in blocks of three.
    solid(&root.path().join("sprites/big/idle.png"), 200, 200, CLEAR);
    let mut stage = stage(root.path());
    pin(&mut stage, "s", "big");
    let picture = compose(&mut stage, (96, 27), Mood::Idle, 3.0);
    let at = |x: u32, y: u32| picture.pixels[(y * 480 + x) as usize];
    let mut flakes = 0;
    for (x, y) in (0..90).flat_map(|y| (0..160).map(move |x| (x * 3, y * 3))) {
        flakes += usize::from(at(x, y) != BLUE);
        for (dx, dy) in [(1, 0), (2, 2), (0, 1)] {
            assert_eq!(at(x, y), at(x + dx, y + dy), "{x},{y}");
        }
    }
    assert!(flakes > 20);
}

#[test]
fn every_state_of_a_large_character_plays_its_frames() {
    let root = temp();
    clear_scene(root.path(), "s", "");
    let moods = [
        ("idle", Mood::Idle),
        ("dance", Mood::Dance),
        ("sing", Mood::Sing),
        ("sleep", Mood::Sleep),
        ("offline", Mood::Offline),
        ("search", Mood::Search),
        ("happy", Mood::Happy),
    ];
    // Two frames in each state, told apart by the second colour.
    for (n, (name, _)) in moods.into_iter().enumerate() {
        let path = root.path().join(format!("sprites/big/{name}.png"));
        png(&path, 400, 200, |x, _| [n as u8, (x / 200) as u8, 200, 255]);
    }
    let mut stage = stage(root.path());
    pin(&mut stage, "s", "big");
    for (n, (_, mood)) in moods.into_iter().enumerate() {
        // Four frames a second, or two beats a second while there are none.
        for (frame, now) in [(0, 0.05), (1, 0.3), (0, 0.55)] {
            let picture = compose(&mut stage, (30, 12), mood, now);
            // Near the feet, where no mark reaches.
            let at = picture.width * (picture.height - 5) + picture.width / 2;
            let found = picture.pixels[at as usize];
            assert_eq!(found, [n as u8, frame, 200, 255], "{mood:?}");
            assert_eq!(picture.scale, 1);
        }
    }
}

#[test]
fn a_still_stage_draws_the_same_picture() {
    let mut stage = Stage::load(None, tuisonic_domain::Lang::Es).0;
    stage.set_animation(Animation::Off);
    let first = compose(&mut stage, (60, 30), Mood::Dance, 1.0)
        .pixels
        .to_vec();
    assert!(compose(&mut stage, (60, 30), Mood::Dance, 7.3).pixels == first);
}

#[test]
fn any_area_can_be_composed() {
    let mut stage = Stage::load(None, tuisonic_domain::Lang::Es).0;
    for size in [(1, 1), (0, 5), (5, 0), (1, 40), (250, 1), (200, 60)] {
        let picture = compose(&mut stage, size, Mood::Search, 1.0);
        assert_eq!(picture.pixels.len() as u32, picture.width * picture.height);
        assert!(picture.width * picture.scale >= u32::from(size.0) * 10);
        assert!(picture.height * picture.scale >= u32::from(size.1) * 20);
    }
}
