//! Shared helpers for the unit tests, and the tests of the public `Stage`.
//! Fixtures are real PNG and TOML files written into temporary folders.

mod compose;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use image::{Rgba, RgbaImage};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use crate::{Animation, Audio, Kind, Mood, Stage};

pub(crate) const RED: [u8; 4] = [255, 0, 0, 255];
pub(crate) const GREEN: [u8; 4] = [0, 255, 0, 255];
pub(crate) const BLUE: [u8; 4] = [0, 0, 255, 255];
pub(crate) const WHITE: [u8; 4] = [255, 255, 255, 255];
pub(crate) const CLEAR: [u8; 4] = [0; 4];

/// A PNG whose pixel colours come from `colour(x, y)`.
pub(crate) fn png(path: &Path, w: u32, h: u32, colour: impl Fn(u32, u32) -> [u8; 4]) {
    make_parents(path);
    RgbaImage::from_fn(w, h, |x, y| Rgba(colour(x, y)))
        .save(path)
        .unwrap();
}

/// A PNG of one colour.
pub(crate) fn solid(path: &Path, w: u32, h: u32, colour: [u8; 4]) {
    png(path, w, h, |_, _| colour);
}

/// Any file with these exact bytes.
pub(crate) fn file(path: &Path, bytes: &[u8]) {
    make_parents(path);
    fs::write(path, bytes).unwrap();
}

fn make_parents(path: &Path) {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).unwrap();
    }
}

/// A character folder with one state drawn as a solid `w`×`h` strip.
pub(crate) fn state(root: &Path, character: &str, state: &str, w: u32, h: u32, colour: [u8; 4]) {
    solid(
        &root
            .join("sprites")
            .join(character)
            .join(format!("{state}.png")),
        w,
        h,
        colour,
    );
}

/// Audio with the given levels and no beat.
pub(crate) fn audio(level: f32, bass: f32) -> Audio {
    Audio {
        level,
        bass,
        treble: 0.0,
        beat: false,
    }
}

/// The same audio with a beat in this frame.
pub(crate) fn beat(level: f32, bass: f32) -> Audio {
    Audio {
        beat: true,
        ..audio(level, bass)
    }
}

/// Loads the built-in art plus `root`, which must hold `sprites/` and `scenes/`.
pub(crate) fn stage(root: &Path) -> Stage {
    Stage::load(Some(root), tuisonic_domain::Lang::Es).0
}

/// Renders one frame of `width`×`height` cells at the origin, with the
/// character area equal to the whole area.
pub(crate) fn frame(
    stage: &mut Stage,
    (width, height): (u16, u16),
    mood: Mood,
    audio: &Audio,
    now: f64,
) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    stage.render(
        &mut buf,
        area,
        area,
        mood,
        audio,
        Duration::from_secs_f64(now),
    );
    buf
}

/// Foreground colour of a cell as RGB, for assertions.
pub(crate) fn rgb(buf: &Buffer, x: u16, y: u16) -> [u8; 3] {
    match buf[(x, y)].fg {
        Color::Rgb(r, g, b) => [r, g, b],
        other => panic!("fg of ({x}, {y}) is {other:?}"),
    }
}

/// Background colour of a cell as RGB, for assertions.
pub(crate) fn bg(buf: &Buffer, x: u16, y: u16) -> [u8; 3] {
    match buf[(x, y)].bg {
        Color::Rgb(r, g, b) => [r, g, b],
        other => panic!("bg of ({x}, {y}) is {other:?}"),
    }
}

/// Pins one name of each kind, so that the frame does not depend on chance.
pub(crate) fn pin(stage: &mut Stage, scene: &str, character: &str) {
    stage.select(Kind::Scene, Some(scene));
    stage.select(Kind::Character, Some(character));
}

/// A 40×20 scene folder, transparent everywhere, so that only the character
/// and the effects show.
pub(crate) fn clear_scene(root: &Path, name: &str, toml: &str) -> PathBuf {
    let dir = root.join("scenes").join(name);
    solid(&dir.join("background.png"), 40, 20, CLEAR);
    file(&dir.join("scene.toml"), toml.as_bytes());
    dir
}

/// Fresh folder for one test, removed when the guard goes out of scope.
pub(crate) fn temp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn pinned_names_stay_and_random_resumes() {
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    solid(&root.path().join("scenes/plain/background.png"), 4, 2, BLUE);
    let mut stage = stage(root.path());

    stage.select(Kind::Character, Some("dot"));
    assert_eq!(stage.current(Kind::Character), Some("dot"));
    assert!(!stage.is_random(Kind::Character));
    stage.shuffle();
    assert_eq!(stage.current(Kind::Character), Some("dot"));

    stage.select(Kind::Character, None);
    assert!(stage.is_random(Kind::Character));
    assert!(stage.current(Kind::Character).is_some());
}

#[test]
fn unknown_or_wrong_kind_names_are_ignored() {
    let root = temp();
    let mut stage = stage(root.path());
    stage.select(Kind::Scene, Some("nope"));
    assert!(stage.is_random(Kind::Scene));

    let character = stage
        .entries()
        .iter()
        .find(|e| e.kind == Kind::Character)
        .map(|e| e.name.clone())
        .unwrap();
    let before = stage.current(Kind::Scene).map(str::to_owned);
    stage.select(Kind::Scene, Some(&character));
    assert!(stage.is_random(Kind::Scene));
    assert_eq!(stage.current(Kind::Scene).map(str::to_owned), before);
}

#[test]
fn entries_list_characters_first_then_scenes_by_title() {
    let root = temp();
    let stage = stage(root.path());
    let kinds: Vec<Kind> = stage.entries().iter().map(|e| e.kind).collect();
    let first_scene = kinds.iter().position(|&k| k == Kind::Scene).unwrap();
    assert!(kinds[..first_scene].iter().all(|&k| k == Kind::Character));
    assert!(kinds[first_scene..].iter().all(|&k| k == Kind::Scene));
    let titles: Vec<String> = stage
        .entries()
        .iter()
        .filter(|e| e.kind == Kind::Scene)
        .map(|e| e.title.to_lowercase())
        .collect();
    let mut sorted = titles.clone();
    sorted.sort();
    assert_eq!(titles, sorted);
}

#[test]
fn lightning_follows_strong_beats_in_full() {
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    clear_scene(root.path(), "storm", "effects = [\"storm\"]\n");
    let mut stage = stage(root.path());
    pin(&mut stage, "storm", "dot");
    frame(&mut stage, (8, 4), Mood::Idle, &audio(0.2, 0.2), 0.0);
    frame(&mut stage, (8, 4), Mood::Idle, &beat(0.9, 0.9), 1.0);
    assert_eq!(stage.motion.flash, Some(1.0));
}

#[test]
fn lightning_is_never_more_often_than_every_three_seconds() {
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    clear_scene(root.path(), "storm", "effects = [\"storm\"]\n");
    let mut stage = stage(root.path());
    pin(&mut stage, "storm", "dot");

    // A beat in every frame, four frames per second for a minute.
    let mut flashes = Vec::new();
    let mut last = None;
    for i in 1..=240 {
        let now = f64::from(i) * 0.25;
        frame(&mut stage, (8, 4), Mood::Idle, &beat(1.0, 1.0), now);
        if stage.motion.flash != last {
            last = stage.motion.flash;
            flashes.push(now);
        }
    }
    assert!(flashes.len() >= 15, "only {} flashes", flashes.len());
    for pair in flashes.windows(2) {
        assert!(pair[1] - pair[0] >= 3.0, "flashes at {pair:?}");
    }
}

#[test]
fn reduced_never_flashes_and_steps_time() {
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    clear_scene(root.path(), "storm", "effects = [\"storm\"]\n");
    let mut stage = stage(root.path());
    pin(&mut stage, "storm", "dot");
    stage.set_animation(Animation::Reduced);
    for i in 1..=240 {
        frame(
            &mut stage,
            (8, 4),
            Mood::Idle,
            &beat(1.0, 1.0),
            f64::from(i) * 0.25,
        );
        assert_eq!(stage.motion.flash, None);
    }
    // Time moves in 125 ms steps: these two instants are the same frame.
    let area = (40, 10);
    let a = frame(&mut stage, area, Mood::Idle, &audio(0.5, 0.5), 10.000);
    let b = frame(&mut stage, area, Mood::Idle, &audio(0.5, 0.5), 10.120);
    assert_eq!(a, b);
    let c = frame(&mut stage, area, Mood::Idle, &audio(0.5, 0.5), 10.130);
    assert_ne!(a, c, "a new step draws a new frame");
}

#[test]
fn off_draws_the_same_still_picture() {
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    clear_scene(root.path(), "storm", "effects = [\"storm\", \"rain\"]\n");
    let mut stage = stage(root.path());
    pin(&mut stage, "storm", "dot");
    stage.set_animation(Animation::Off);
    let a = frame(&mut stage, (12, 6), Mood::Dance, &beat(1.0, 1.0), 1.0);
    let b = frame(&mut stage, (12, 6), Mood::Dance, &beat(0.3, 0.1), 42.5);
    assert_eq!(a, b);
    assert_eq!(stage.motion.flash, None);
}

#[test]
fn same_time_and_audio_draw_the_same_buffer() {
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    clear_scene(
        root.path(),
        "rain",
        "effects = [\"rain\", \"snow\", \"fireflies\"]\n",
    );
    let mut first = stage(root.path());
    let mut second = stage(root.path());
    pin(&mut first, "rain", "dot");
    pin(&mut second, "rain", "dot");
    let sequence = [
        (0.5, audio(0.4, 0.2)),
        (0.75, beat(0.9, 0.8)),
        (1.0, audio(0.1, 0.0)),
    ];
    for (now, sound) in &sequence {
        let a = frame(&mut first, (16, 6), Mood::Idle, sound, *now);
        let b = frame(&mut second, (16, 6), Mood::Idle, sound, *now);
        assert_eq!(a, b, "at {now}");
        // Drawing the same instant again changes nothing.
        let again = frame(&mut first, (16, 6), Mood::Idle, sound, *now);
        assert_eq!(a, again, "again at {now}");
    }
}

#[test]
fn a_user_scene_pinned_by_name_is_drawn() {
    let root = temp();
    state(root.path(), "dot", "idle", 2, 2, RED);
    clear_scene(root.path(), "mine", "sky = \"#000000\"\n");
    let mut stage = stage(root.path());
    stage.select(Kind::Scene, Some("mine"));
    assert_eq!(stage.current(Kind::Scene), Some("mine"));
    assert!(
        stage
            .entries()
            .iter()
            .any(|e| e.name == "mine" && e.personal)
    );
}

#[test]
fn check_reads_only_the_folder_and_reports_what_is_broken() {
    let root = temp();
    solid(&root.path().join("sprites/dot.png"), 8, 8, RED);
    file(&root.path().join("sprites/bad/idle.png"), b"not a png");
    let checked = crate::check(root.path(), tuisonic_domain::Lang::Es);
    assert_eq!(checked.entries.len(), 1);
    assert_eq!(checked.entries[0].name, "dot");
    assert!(checked.entries[0].personal);
    assert_eq!(checked.warnings.len(), 1);
    assert!(checked.warnings[0].contains("bad"));
    assert!(checked.warnings[0].contains("no es un PNG válido"));
}

#[test]
fn check_of_a_missing_folder_has_nothing_to_report() {
    let root = temp();
    let checked = crate::check(&root.path().join("nope"), tuisonic_domain::Lang::En);
    assert!(checked.entries.is_empty());
    assert!(checked.warnings.is_empty());
}

#[test]
fn preview_draws_a_named_item_and_none_for_an_unknown_one() {
    let mut stage = Stage::load(None, tuisonic_domain::Lang::Es).0;
    let text = crate::preview(&mut stage, "gato", (20, 6)).unwrap();
    assert_eq!(text.lines().count(), 6);
    assert!(text.contains("\x1b[38;2;"));
    assert!(crate::preview(&mut stage, "nadie", (20, 6)).is_none());
}

#[test]
fn ansi_uses_the_terminal_colours_for_the_others() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
    buf[(0, 0)]
        .set_symbol("▀")
        .set_fg(Color::Rgb(1, 2, 3))
        .set_bg(Color::Reset);
    assert_eq!(
        crate::ansi(&buf),
        "\x1b[38;2;1;2;3m\x1b[49m▀\x1b[39m\x1b[49m \x1b[0m\n"
    );
}
