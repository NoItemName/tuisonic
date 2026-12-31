//! Placement and layering of the scene, the character and its moods, checked
//! on the cells of a real ratatui buffer.
//!
//! Geometry used below: an area of W×H cells is a canvas of W×2H pixels. A
//! scene that is as tall as the canvas lands at row 0. A character with no
//! ground stands on the bottom row.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use std::time::Duration;

use super::*;
use crate::library::Library;
use crate::tests::{
    BLUE, CLEAR, GREEN, RED, WHITE, audio, beat, bg, clear_scene, file, frame, pin, png, rgb,
    solid, stage, state, temp,
};
use crate::{Animation, Kind, Stage};

const YELLOW: [u8; 4] = [255, 255, 0, 255];
const RED_RGB: [u8; 3] = [255, 0, 0];
const GREEN_RGB: [u8; 3] = [0, 255, 0];

/// Whether any cell shows this colour as foreground or background.
fn shows(buf: &Buffer, colour: [u8; 3]) -> bool {
    let want = Color::Rgb(colour[0], colour[1], colour[2]);
    buf.content()
        .iter()
        .any(|cell| cell.fg == want || cell.bg == want)
}

fn canvas(width: i32, height: i32) -> Canvas {
    let mut canvas = Canvas::default();
    canvas.reset(width, height);
    canvas
}

/// Only the scene: no character, so its position is not in the way.
fn scene_only(stage: &mut Stage, scene: &str) {
    stage.select(Kind::Scene, Some(scene));
    stage.select(Kind::Character, None);
}

#[test]
fn a_scene_as_tall_as_the_canvas_is_drawn_at_full_size() {
    let root = temp();
    solid(&root.path().join("scenes/s/background.png"), 40, 20, RED);
    file(&root.path().join("scenes/s/scene.toml"), b"ground = 15\n");
    let library = Library::load(Some(root.path()), tuisonic_domain::Lang::Es);
    let scene = &library.scenes["s"];
    // The canvas is as wide as the scene, so it stays whole and the top is cut.
    assert_eq!(scene_size((40, 20), &canvas(40, 12)), (40, 20));
    let place = Placement::new(scene, &canvas(40, 12));
    assert_eq!((place.x, place.y, place.width), (0, -8, 40));
    assert_eq!(place.ground(scene), Some(7));
}

#[test]
fn a_scene_fits_the_canvas_height_by_any_fraction() {
    // Shrunk and grown, keeping 16:9.
    assert_eq!(scene_size((160, 90), &canvas(40, 80)), (143, 80));
    assert_eq!(scene_size((160, 90), &canvas(40, 135)), (240, 135));
    assert_eq!(scene_size((320, 180), &canvas(40, 60)), (107, 60));
}

#[test]
fn a_wide_canvas_is_covered_while_most_of_the_height_stays() {
    // 84 wide needs 47 rows, of which 32 are visible.
    assert_eq!(scene_size((160, 90), &canvas(84, 32)), (84, 47));
    // Never so much that less than 60 % of the height is visible.
    assert_eq!(scene_size((160, 90), &canvas(160, 24)), (72, 40));
    // Nor beyond full size, unless the height asks for it.
    assert_eq!(scene_size((160, 90), &canvas(400, 80)), (160, 90));
}

#[test]
fn the_resized_scene_keeps_ground_and_sky_in_step() {
    let root = temp();
    png(
        &root.path().join("scenes/s/background.png"),
        8,
        8,
        |_, y| if y < 4 { BLUE } else { RED },
    );
    file(&root.path().join("scenes/s/scene.toml"), b"ground = 6\n");
    let library = Library::load(Some(root.path()), tuisonic_domain::Lang::Es);
    let half = library.scenes["s"].resized(4, 4);
    assert_eq!(half.ground, Some(3));
    let place = Placement::new(&half, &canvas(4, 4));
    assert!(place.is_sky(&half, 2, 1), "blue half");
    assert!(!place.is_sky(&half, 2, 2), "red half");
}

#[test]
fn sky_is_everything_above_the_scene_and_only_sky_colours_inside_it() {
    let root = temp();
    // Top row blue, and the upper half of both sides blue; everything else red.
    // Blue is the only sky colour, so the red interior is not sky.
    png(
        &root.path().join("scenes/s/background.png"),
        4,
        4,
        |x, y| {
            if y == 0 || ((x == 0 || x == 3) && y < 2) {
                BLUE
            } else {
                RED
            }
        },
    );
    let library = Library::load(Some(root.path()), tuisonic_domain::Lang::Es);
    let scene = &library.scenes["s"];
    let place = Placement::new(scene, &canvas(4, 12));
    // The scene is 4 rows tall in a canvas of 12, so it starts at row 8.
    assert_eq!(place.y, 8);
    assert!(place.is_sky(scene, 1, 7), "above the scene");
    assert!(place.is_sky(scene, 1, 8), "top row of the scene");
    assert!(place.is_sky(scene, 0, 9), "blue side below the top row");
    assert!(!place.is_sky(scene, 1, 9), "red interior");
    assert!(place.is_sky(scene, -40, 8), "far left clamps to the edge");
    assert!(
        !place.is_sky(scene, 400, 10),
        "far right clamps to the edge"
    );
}

#[test]
fn without_a_ground_there_is_no_ground_row() {
    let root = temp();
    solid(&root.path().join("scenes/s/background.png"), 4, 4, RED);
    let library = Library::load(Some(root.path()), tuisonic_domain::Lang::Es);
    let scene = &library.scenes["s"];
    assert_eq!(Placement::new(scene, &canvas(4, 12)).ground(scene), None);
}

#[test]
fn the_scene_fills_the_canvas_pixel_for_pixel() {
    let root = temp();
    png(
        &root.path().join("scenes/columns/background.png"),
        8,
        4,
        |x, _| [10 * x as u8 + 10, 0, 0, 255],
    );
    let mut stage = stage(root.path());
    scene_only(&mut stage, "columns");
    // Area 8×2 is canvas 8×4, exactly the scene.
    let buf = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    for x in 0..8u16 {
        let expected = [10 * x as u8 + 10, 0, 0];
        assert_eq!(rgb(&buf, x, 0), expected, "column {x}, row 0");
        assert_eq!(bg(&buf, x, 0), expected, "column {x}, row 1");
        assert_eq!(rgb(&buf, x, 1), expected, "column {x}, row 2");
        assert_eq!(bg(&buf, x, 1), expected, "column {x}, row 3");
    }
}

#[test]
fn a_wide_scene_is_cropped_from_the_middle() {
    let root = temp();
    png(
        &root.path().join("scenes/columns/background.png"),
        8,
        4,
        |x, _| [10 * x as u8 + 10, 0, 0, 255],
    );
    let mut stage = stage(root.path());
    scene_only(&mut stage, "columns");
    // Canvas 4×4 centres the 8-wide scene: canvas column 0 is scene column 2.
    let buf = frame(&mut stage, (4, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    assert_eq!(rgb(&buf, 0, 0), [30, 0, 0]);
    assert_eq!(rgb(&buf, 3, 0), [60, 0, 0]);
}

#[test]
fn a_scene_too_tall_for_the_canvas_is_halved_by_box_average() {
    let root = temp();
    // Left half red, right half green. Four canvas rows show 8 scene rows at
    // half size: each canvas pixel is a 2×2 block of the scene, and the block
    // edges fall on the colour edge.
    png(
        &root.path().join("scenes/down/background.png"),
        8,
        8,
        |x, _| {
            if x < 4 { RED } else { GREEN }
        },
    );
    let mut stage = stage(root.path());
    scene_only(&mut stage, "down");
    // Area 4×2 is canvas 4×4, exactly half size.
    let buf = frame(&mut stage, (4, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    assert_eq!(rgb(&buf, 0, 0), RED_RGB);
    assert_eq!(rgb(&buf, 1, 0), RED_RGB, "scene columns 2-3 are still red");
    assert_eq!(rgb(&buf, 2, 0), GREEN_RGB, "scene columns 4-5 are green");
    assert_eq!(rgb(&buf, 3, 0), GREEN_RGB);
    assert_eq!(bg(&buf, 2, 1), GREEN_RGB);
}

#[test]
fn a_narrow_scene_repeats_its_edge_columns() {
    let root = temp();
    png(
        &root.path().join("scenes/narrow/background.png"),
        2,
        4,
        |x, _| [100 + 10 * x as u8, 50, 50, 255],
    );
    let mut stage = stage(root.path());
    scene_only(&mut stage, "narrow");
    // Canvas 8×4: the 2×4 scene sits at column 3.
    let buf = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    assert_eq!(rgb(&buf, 0, 0), [100, 50, 50], "left side repeats column 0");
    assert_eq!(rgb(&buf, 3, 0), [100, 50, 50], "first column of the scene");
    assert_eq!(rgb(&buf, 4, 0), [110, 50, 50], "last column of the scene");
    assert_eq!(rgb(&buf, 7, 0), [110, 50, 50], "right side repeats it");
}

#[test]
fn a_small_scene_grows_to_fill_the_height_with_its_character() {
    let root = temp();
    solid(&root.path().join("scenes/s/background.png"), 8, 4, GREEN);
    file(&root.path().join("scenes/s/scene.toml"), b"ground = 3\n");
    state(root.path(), "box", "idle", 2, 2, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "s", "box");
    // Canvas 16×8 is twice the scene: the 2×2 figure becomes 4×4, feet on row 6.
    let buf = frame(&mut stage, (16, 4), Mood::Idle, &audio(0.0, 0.0), 0.0);
    assert_eq!(rgb(&buf, 0, 0), GREEN_RGB, "no sky band above");
    assert_eq!(bg(&buf, 6, 1), RED_RGB, "row 3 is the figure");
    assert_eq!(bg(&buf, 9, 2), RED_RGB, "four columns, four rows");
    assert_eq!(rgb(&buf, 10, 2), GREEN_RGB);
    assert_eq!(rgb(&buf, 6, 3), RED_RGB, "row 6 is the feet");
    assert_eq!(bg(&buf, 6, 3), GREEN_RGB);
}

#[test]
fn a_figure_snaps_to_the_largest_whole_multiple_that_fits() {
    let src = (4, 4);
    // Scene at 2.5 times: the 10 × 10 target becomes 2 × 2 blocks, 8 × 8.
    assert_eq!(figure_size(src, (5, 2), (100, 100)), (8, 8));
    // Exactly 3 times: whole already.
    assert_eq!(figure_size(src, (3, 1), (100, 100)), (12, 12));
    // 3 times, but only 10 × 10 fits: the largest whole factor, 2, is used.
    assert_eq!(figure_size(src, (3, 1), (10, 10)), (8, 8));
    // Between 1 and 2 times: the source size, the rest of the room stays empty.
    assert_eq!(figure_size(src, (3, 2), (100, 100)), (4, 4));
}

#[test]
fn a_figure_smaller_than_its_source_keeps_its_fractional_size() {
    // Half size: no whole factor, so the 2 × 2 target stays as it is.
    assert_eq!(figure_size((4, 4), (1, 2), (100, 100)), (2, 2));
    // Uneven targets snap each axis by the same factor, the smaller one.
    assert_eq!(figure_size((6, 4), (5, 4), (100, 100)), (6, 4));
    assert_eq!(figure_size((6, 4), (2, 1), (100, 100)), (12, 8));
}

/// A clear scene as tall as a canvas of `height` rows, so figures keep their
/// full size.
fn unscaled(root: &std::path::Path, height: u32) {
    solid(
        &root.join("scenes/open/background.png"),
        height,
        height,
        CLEAR,
    );
}

#[test]
fn transparent_pixels_leave_the_cell_background_alone() {
    let root = temp();
    // Top-left pixel clear: its cell shows the bottom pixel only.
    png(
        &root.path().join("scenes/half/background.png"),
        8,
        4,
        |x, y| {
            if x == 0 && y == 0 { CLEAR } else { RED }
        },
    );
    // Bottom-left pair clear: that whole cell is left as it was.
    png(
        &root.path().join("scenes/none/background.png"),
        8,
        4,
        |x, y| {
            if x == 0 && y >= 2 { CLEAR } else { RED }
        },
    );
    let mut stage = stage(root.path());
    let area = Rect::new(0, 0, 8, 2);

    stage.select(Kind::Scene, Some("half"));
    stage.select(Kind::Character, None);
    let mut buf = Buffer::empty(area);
    buf[(0, 0)].set_bg(Color::Rgb(1, 2, 3));
    stage.render(
        &mut buf,
        area,
        area,
        Mood::Idle,
        &audio(0.0, 0.0),
        Duration::ZERO,
    );
    assert_eq!(buf[(0, 0)].symbol(), "▄", "only the bottom pixel shows");
    assert_eq!(rgb(&buf, 0, 0), RED_RGB);
    assert_eq!(bg(&buf, 0, 0), [1, 2, 3], "the cell keeps its background");

    stage.select(Kind::Scene, Some("none"));
    let mut buf = Buffer::empty(area);
    buf[(0, 1)].set_bg(Color::Rgb(1, 2, 3));
    stage.render(
        &mut buf,
        area,
        area,
        Mood::Idle,
        &audio(0.0, 0.0),
        Duration::ZERO,
    );
    assert_eq!(
        buf[(0, 1)].symbol(),
        " ",
        "nothing is drawn in a clear cell"
    );
    assert_eq!(bg(&buf, 0, 1), [1, 2, 3]);
    assert_eq!(buf[(1, 1)].symbol(), "▀", "the neighbour is drawn");
}

#[test]
fn layers_go_background_then_lights_then_foreground() {
    let root = temp();
    let dir = root.path().join("scenes/layers");
    solid(&dir.join("background.png"), 8, 4, RED);
    png(&dir.join("lights.png"), 8, 4, |x, _| {
        if x == 0 || x == 1 { YELLOW } else { CLEAR }
    });
    png(&dir.join("foreground.png"), 8, 4, |x, _| {
        if x == 0 { BLUE } else { CLEAR }
    });
    let mut stage = stage(root.path());
    scene_only(&mut stage, "layers");
    let buf = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    assert_eq!(rgb(&buf, 0, 0), [0, 0, 255], "foreground covers the light");
    assert_eq!(rgb(&buf, 1, 0), [255, 255, 0], "light over background");
    assert_eq!(rgb(&buf, 2, 0), RED_RGB, "background alone");
}

#[test]
fn a_beat_light_breathes_with_the_pulse_and_a_bass_light_with_bass() {
    let root = temp();
    let dir = root.path().join("scenes/lamp");
    solid(&dir.join("background.png"), 8, 4, RED);
    solid(&dir.join("lights.png"), 8, 4, YELLOW);
    file(&dir.join("scene.toml"), b"[lights]\nreact = \"beat\"\n");
    let dir = root.path().join("scenes/bass");
    solid(&dir.join("background.png"), 8, 4, RED);
    solid(&dir.join("lights.png"), 8, 4, YELLOW);
    file(&dir.join("scene.toml"), b"[lights]\nreact = \"bass\"\n");

    let mut stage = stage(root.path());
    scene_only(&mut stage, "lamp");
    // Without a beat the light sits at 55 %: green 255 × 0.55 = 140.
    let resting = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 2.0);
    assert_eq!(rgb(&resting, 0, 0), [255, 140, 0]);
    // On the beat it is at full strength.
    let lit = frame(&mut stage, (8, 2), Mood::Idle, &beat(0.0, 0.0), 3.0);
    assert_eq!(rgb(&lit, 0, 0), [255, 255, 0]);

    // A fresh stage, so that the motion starts from rest.
    let mut stage = Stage::load(Some(root.path()), tuisonic_domain::Lang::Es).0;
    scene_only(&mut stage, "bass");
    // 45 % without bass: 255 × 0.45 = 114.75, which is 114.
    let quiet = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 1.0);
    assert_eq!(rgb(&quiet, 0, 0), [255, 114, 0]);
}

#[test]
fn a_flickering_light_stays_between_65_and_100_percent() {
    let root = temp();
    let dir = root.path().join("scenes/candle");
    solid(&dir.join("background.png"), 8, 4, RED);
    solid(&dir.join("lights.png"), 8, 4, YELLOW);
    file(&dir.join("scene.toml"), b"[lights]\nreact = \"flicker\"\n");
    let mut stage = stage(root.path());
    scene_only(&mut stage, "candle");
    let mut seen = std::collections::BTreeSet::new();
    for i in 0..60 {
        let now = f64::from(i) * 0.11;
        let buf = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), now);
        let green = rgb(&buf, 0, 0)[1];
        assert!((165..=255).contains(&green), "green {green} at {now}");
        seen.insert(green);
    }
    assert!(seen.len() > 3, "the light should flicker: {seen:?}");
}

#[test]
fn the_character_stands_on_the_ground_row() {
    let root = temp();
    let dir = root.path().join("scenes/ground");
    solid(&dir.join("background.png"), 8, 4, GREEN);
    file(&dir.join("scene.toml"), b"ground = 2\n");
    state(root.path(), "box", "idle", 2, 2, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "ground", "box");
    let buf = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    // Ground row 2 is the feet, so the figure covers rows 1 and 2 at columns 3
    // and 4, the centre of the 8-wide canvas.
    assert_eq!(rgb(&buf, 3, 0), GREEN_RGB, "row 0 is background");
    assert_eq!(bg(&buf, 3, 0), RED_RGB, "row 1 is the figure");
    assert_eq!(rgb(&buf, 3, 1), RED_RGB, "row 2 is the figure");
    assert_eq!(bg(&buf, 3, 1), GREEN_RGB, "row 3 is background");
}

#[test]
fn a_character_is_clipped_to_its_area() {
    let root = temp();
    let dir = root.path().join("scenes/ground");
    solid(&dir.join("background.png"), 8, 4, GREEN);
    file(&dir.join("scene.toml"), b"ground = 2\n");
    state(root.path(), "box", "idle", 2, 2, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "ground", "box");
    let area = Rect::new(0, 0, 4, 2);
    let mut buf = Buffer::empty(area);
    // One cell in the corner: the figure shrinks to fit it.
    stage.render(
        &mut buf,
        area,
        Rect::new(0, 0, 1, 1),
        Mood::Idle,
        &audio(0.0, 0.0),
        Duration::ZERO,
    );
    assert_eq!(bg(&buf, 0, 0), RED_RGB, "the figure is in the corner");
    for x in 1..4 {
        assert_ne!(bg(&buf, x, 0), RED_RGB, "column {x} is outside the area");
    }
}

#[test]
fn a_scene_without_ground_shows_no_character_unless_pinned() {
    let root = temp();
    clear_scene(root.path(), "open", "");
    state(root.path(), "ghost", "idle", 2, 2, [1, 254, 3, 255]);
    let colour = [1, 254, 3];
    let mut stage = stage(root.path());
    scene_only(&mut stage, "open");
    for _ in 0..5 {
        stage.shuffle();
        let buf = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
        assert!(!shows(&buf, colour), "no ground, so no figure");
    }
    stage.select(Kind::Character, Some("ghost"));
    let buf = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    assert!(shows(&buf, colour), "a pinned figure is drawn anyway");
}

#[test]
fn zero_and_tiny_areas_draw_without_panicking() {
    let root = temp();
    clear_scene(root.path(), "open", "");
    state(root.path(), "dot", "idle", 2, 2, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "open", "dot");
    let mut buf = Buffer::empty(Rect::new(0, 0, 6, 3));
    let untouched = buf.clone();
    stage.render(
        &mut buf,
        Rect::new(0, 0, 0, 0),
        Rect::new(0, 0, 0, 0),
        Mood::Idle,
        &audio(0.0, 0.0),
        Duration::ZERO,
    );
    assert_eq!(buf, untouched, "a zero area changes nothing");

    // One cell: the figure shrinks to a single pixel on its bottom half.
    stage.render(
        &mut buf,
        Rect::new(2, 1, 1, 1),
        Rect::new(2, 1, 1, 1),
        Mood::Idle,
        &audio(0.0, 0.0),
        Duration::from_secs(1),
    );
    assert_eq!(buf[(2, 1)].symbol(), "▄");
    assert_eq!(rgb(&buf, 2, 1), RED_RGB);

    // A character area of zero height and one of zero width draw nothing extra.
    let mut empty_chars = Buffer::empty(Rect::new(0, 0, 6, 3));
    let before = empty_chars.clone();
    for character in [Rect::new(0, 0, 6, 0), Rect::new(0, 0, 0, 3)] {
        stage.render(
            &mut empty_chars,
            Rect::new(0, 0, 6, 3),
            character,
            Mood::Idle,
            &audio(0.0, 0.0),
            Duration::from_secs(1),
        );
    }
    assert_eq!(empty_chars, before, "no room for the character");
}

#[test]
fn an_area_partly_outside_the_buffer_shows_the_same_cells() {
    let root = temp();
    png(
        &root.path().join("scenes/columns/background.png"),
        8,
        8,
        |x, y| [10 * x as u8 + 10, 20 * y as u8, 0, 255],
    );
    state(root.path(), "dot", "idle", 2, 2, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "columns", "dot");
    let area = Rect::new(3, 1, 8, 4);
    let now = Duration::from_secs(2);
    let mut full = Buffer::empty(Rect::new(0, 0, 12, 6));
    stage.render(&mut full, area, area, Mood::Idle, &audio(0.2, 0.2), now);
    let mut small = Buffer::empty(Rect::new(0, 0, 6, 3));
    stage.render(&mut small, area, area, Mood::Idle, &audio(0.2, 0.2), now);
    for x in 0..6u16 {
        for y in 0..3u16 {
            assert_eq!(small[(x, y)], full[(x, y)], "cell ({x}, {y})");
        }
    }
    // Area column 0 is canvas column 0: scene column 0, the first row shown.
    assert_eq!(rgb(&small, 3, 1), [10, 0, 0], "the visible part is drawn");

    let mut far = Buffer::empty(Rect::new(0, 0, 4, 4));
    let untouched = far.clone();
    stage.render(
        &mut far,
        Rect::new(20, 20, 8, 4),
        Rect::new(20, 20, 8, 4),
        Mood::Idle,
        &audio(0.0, 0.0),
        now,
    );
    assert_eq!(far, untouched, "an area entirely outside draws nothing");
}

#[test]
fn moods_with_their_own_art_show_it() {
    let root = temp();
    unscaled(root.path(), 8);
    let art: [(&str, [u8; 4]); 6] = [
        ("idle", RED),
        ("dance", BLUE),
        ("sleep", GREEN),
        ("offline", WHITE),
        ("search", [200, 100, 0, 255]),
        ("happy", [0, 200, 200, 255]),
    ];
    for (name, colour) in art {
        state(root.path(), "cat", name, 4, 4, colour);
    }
    let mut stage = stage(root.path());
    pin(&mut stage, "open", "cat");
    let moods = [
        (Mood::Idle, RED_RGB),
        (Mood::Dance, [0, 0, 255]),
        (Mood::Sleep, GREEN_RGB),
        (Mood::Offline, [255, 255, 255]),
        (Mood::Search, [200, 100, 0]),
        (Mood::Happy, [0, 200, 200]),
    ];
    for (mood, colour) in moods {
        // Area 8×4 is canvas 8×8; a 4×4 figure stands on the bottom, rows 4-7,
        // so cell row 2 is entirely the figure.
        let buf = frame(&mut stage, (8, 4), mood, &audio(0.0, 0.0), 0.0);
        assert_eq!(rgb(&buf, 3, 2), colour, "{mood:?}");
        assert_eq!(bg(&buf, 3, 2), colour, "{mood:?} lower half");
    }
}

#[test]
fn a_mood_without_its_art_falls_back_in_order() {
    let root = temp();
    unscaled(root.path(), 8);
    state(root.path(), "cat", "idle", 4, 4, RED);
    state(root.path(), "cat", "dance", 4, 4, BLUE);
    let mut stage = stage(root.path());
    pin(&mut stage, "open", "cat");
    // Happy falls back to dance, which is there.
    let buf = frame(&mut stage, (8, 4), Mood::Happy, &audio(0.0, 0.0), 0.0);
    assert_eq!(rgb(&buf, 3, 2), [0, 0, 255]);
    // Sleep and search fall back to idle, whose figure is red. The marks they
    // add are drawn above and to the right, not over this cell.
    for mood in [Mood::Sleep, Mood::Search] {
        let buf = frame(&mut stage, (8, 4), mood, &audio(0.0, 0.0), 0.0);
        assert_eq!(rgb(&buf, 3, 2), RED_RGB, "{mood:?}");
    }
    // Offline greys the art that is not an offline one: red becomes 76 grey.
    let buf = frame(&mut stage, (8, 4), Mood::Offline, &audio(0.0, 0.0), 0.0);
    assert_eq!(rgb(&buf, 3, 2), [76, 76, 76]);
}

#[test]
fn sleepers_snore_and_searchers_show_a_magnifier() {
    let root = temp();
    clear_scene(root.path(), "open", "");
    state(root.path(), "cat", "idle", 4, 4, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "open", "cat");
    let sleeping = frame(&mut stage, (12, 6), Mood::Sleep, &audio(0.0, 0.0), 0.0);
    assert!(shows(&sleeping, [200, 220, 255]), "zzz");
    let searching = frame(&mut stage, (12, 6), Mood::Search, &audio(0.0, 0.0), 0.0);
    assert!(shows(&searching, [255, 224, 130]), "magnifier");
    let awake = frame(&mut stage, (12, 6), Mood::Idle, &audio(0.0, 0.0), 0.0);
    assert!(!shows(&awake, [200, 220, 255]));
    assert!(!shows(&awake, [255, 224, 130]));
}

#[test]
fn dance_frames_follow_the_beats() {
    let root = temp();
    unscaled(root.path(), 8);
    let dir = root.path().join("sprites/disco");
    png(&dir.join("idle.png"), 4, 4, |_, _| RED);
    // Two 4×4 frames side by side: red, then blue.
    png(
        &dir.join("dance.png"),
        8,
        4,
        |x, _| if x < 4 { RED } else { BLUE },
    );
    file(&dir.join("sprite.toml"), b"[dance]\nbeats = 2\n");
    let mut stage = stage(root.path());
    pin(&mut stage, "open", "disco");
    // First beat, at 120 bpm: the cycle is half done, which is the second frame.
    let first = frame(&mut stage, (8, 4), Mood::Dance, &beat(0.0, 0.0), 0.5);
    assert_eq!(rgb(&first, 3, 2), [0, 0, 255]);
    // Second beat: the cycle starts again.
    let second = frame(&mut stage, (8, 4), Mood::Dance, &beat(0.0, 0.0), 1.0);
    assert_eq!(rgb(&second, 3, 2), RED_RGB);
}

#[test]
fn an_idle_only_character_hops_on_the_beat_when_dancing() {
    let root = temp();
    unscaled(root.path(), 8);
    state(root.path(), "cat", "idle", 4, 4, RED);
    // A beat at 1.0 s, then a quarter of a beat later the figure is at its
    // highest: three pixels up.
    let mut dancing = stage(root.path());
    pin(&mut dancing, "open", "cat");
    frame(&mut dancing, (8, 4), Mood::Dance, &beat(0.0, 0.0), 1.0);
    let hopped = frame(&mut dancing, (8, 4), Mood::Dance, &audio(0.0, 0.0), 1.25);
    let mut still = stage(root.path());
    pin(&mut still, "open", "cat");
    let idle = frame(&mut still, (8, 4), Mood::Idle, &audio(0.0, 0.0), 1.25);
    assert_eq!(idle[(3, 0)].symbol(), " ", "standing: nothing in row 0");
    assert_eq!(
        hopped[(3, 0)].symbol(),
        "▄",
        "hopping: the top reaches row 0"
    );
}

#[test]
fn a_still_animation_does_not_move_the_art() {
    let root = temp();
    clear_scene(root.path(), "open", "");
    state(root.path(), "cat", "idle", 4, 4, RED);
    let mut stage = stage(root.path());
    stage.set_animation(Animation::Off);
    pin(&mut stage, "open", "cat");
    let a = frame(&mut stage, (8, 4), Mood::Dance, &beat(1.0, 1.0), 1.0);
    let b = frame(&mut stage, (8, 4), Mood::Dance, &beat(1.0, 1.0), 9.0);
    assert_eq!(a, b);
    assert!(shows(&a, RED_RGB));
}

#[test]
fn a_still_scene_draws_the_same_frame_twice() {
    let root = temp();
    let dir = root.path().join("scenes/lamp");
    solid(&dir.join("background.png"), 8, 4, RED);
    solid(&dir.join("lights.png"), 8, 4, YELLOW);
    let mut stage = stage(root.path());
    scene_only(&mut stage, "lamp");
    let a = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    let b = frame(&mut stage, (8, 2), Mood::Idle, &audio(0.0, 0.0), 0.0);
    assert_eq!(a, b, "lights do not accumulate between frames");
}

#[test]
fn singing_falls_back_to_dance_and_then_to_idle() {
    let root = temp();
    unscaled(root.path(), 8);
    let mut shown = Vec::new();
    for (name, colour) in [("idle", RED), ("dance", BLUE), ("sing", GREEN)] {
        state(root.path(), "cat", name, 4, 4, colour);
        let mut stage = stage(root.path());
        pin(&mut stage, "open", "cat");
        let buf = frame(&mut stage, (8, 4), Mood::Sing, &audio(0.0, 0.0), 0.0);
        shown.push(rgb(&buf, 3, 2));
    }
    assert_eq!(shown, [RED_RGB, [0, 0, 255], GREEN_RGB]);
}

#[test]
fn without_its_art_singing_looks_just_like_dancing() {
    let root = temp();
    unscaled(root.path(), 16);
    state(root.path(), "cat", "idle", 4, 4, RED);
    let mut stage = stage(root.path());
    pin(&mut stage, "open", "cat");
    for now in [0.0, 0.1, 0.25, 0.4, 0.6] {
        let dance = frame(&mut stage, (12, 8), Mood::Dance, &audio(0.0, 0.0), now);
        let sing = frame(&mut stage, (12, 8), Mood::Sing, &audio(0.0, 0.0), now);
        assert_eq!(dance, sing, "{now}");
    }
}
