//! Renders the library to PNG files to look at it without a terminal.
//!
//! `render sheets <out-dir>`: one contact sheet per scene and one of moods.
//! `render one <scene> <character> <mood> <seconds> <WxH> <out.png>`
//! `render bench`: average render time of a 160x45 area.
//! `render check <personal-dir>`: prints the loading warnings.

use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use image::{Rgba, RgbaImage};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use tuisonic_art::{Audio, Kind, Mood, Stage};

const MOODS: [(&str, Mood); 7] = [
    ("idle", Mood::Idle),
    ("dance", Mood::Dance),
    ("sing", Mood::Sing),
    ("sleep", Mood::Sleep),
    ("offline", Mood::Offline),
    ("search", Mood::Search),
    ("happy", Mood::Happy),
];

fn audio(frame: u64) -> Audio {
    Audio {
        level: 0.7,
        bass: 0.7,
        treble: 0.5,
        beat: frame.is_multiple_of(15),
    }
}

/// Plays the music up to `seconds` and returns the last frame.
fn shot(stage: &mut Stage, (w, h): (u16, u16), mood: Mood, seconds: f64) -> Buffer {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    let last = (seconds * 30.0) as u64;
    for frame in last.saturating_sub(90)..=last {
        buf = Buffer::empty(area);
        let now = Duration::from_secs_f64(frame as f64 / 30.0);
        stage.render(&mut buf, area, area, mood, &audio(frame), now);
    }
    buf
}

fn paint(image: &mut RgbaImage, buf: &Buffer, left: u32, top: u32) {
    let rgb = |c: Color| match c {
        Color::Rgb(r, g, b) => Rgba([r, g, b, 255]),
        _ => Rgba([30, 30, 36, 255]),
    };
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            let Some(cell) = buf.cell((x, y)) else {
                continue;
            };
            let (upper, lower) = match cell.symbol() {
                "▀" => (cell.fg, cell.bg),
                "▄" => (cell.bg, cell.fg),
                _ => (cell.bg, cell.bg),
            };
            for dy in 0..16 {
                let colour = rgb(if dy < 8 { upper } else { lower });
                for dx in 0..8 {
                    image.put_pixel(
                        left + u32::from(x) * 8 + dx,
                        top + u32::from(y) * 16 + dy,
                        colour,
                    );
                }
            }
        }
    }
}

fn blank(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_pixel(width, height, Rgba([90, 90, 90, 255]))
}

fn names(stage: &Stage, kind: Kind) -> Vec<String> {
    let entries = stage.entries().iter().filter(|e| e.kind == kind);
    entries.map(|e| e.name.clone()).collect()
}

fn sheets(stage: &mut Stage, out: &Path) -> Result<(), Box<dyn Error>> {
    let characters = names(stage, Kind::Character);
    for (i, scene) in names(stage, Kind::Scene).iter().enumerate() {
        stage.select(Kind::Scene, Some(scene));
        let character = characters.get(i % characters.len().max(1));
        stage.select(Kind::Character, character.map(String::as_str));
        // 160x45 on top; 84x16 and 40x12 below.
        let mut image = blank(1280, 720 + 8 + 256);
        paint(&mut image, &shot(stage, (160, 45), Mood::Dance, 8.1), 0, 0);
        paint(
            &mut image,
            &shot(stage, (84, 16), Mood::Dance, 8.35),
            0,
            728,
        );
        paint(
            &mut image,
            &shot(stage, (40, 12), Mood::Sleep, 9.2),
            680,
            728,
        );
        image.save(out.join(format!("sheet-{scene}.png")))?;
    }
    // Every character in every mood.
    stage.select(Kind::Scene, Some("casa-lluvia"));
    let mut image = blank(MOODS.len() as u32 * 328, characters.len() as u32 * 328);
    for (row, character) in characters.iter().enumerate() {
        for (col, (_, mood)) in MOODS.iter().enumerate() {
            stage.select(Kind::Character, Some(character));
            let buf = shot(stage, (40, 20), *mood, 8.2);
            paint(&mut image, &buf, col as u32 * 328, row as u32 * 328);
        }
    }
    image.save(out.join("sheet-moods.png"))?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (mut stage, warnings) = Stage::load(None, tuisonic_domain::Lang::Es);
    for warning in &warnings {
        println!("aviso: {warning}");
    }
    match args.as_slice() {
        ["sheets", out] => sheets(&mut stage, Path::new(out))?,
        ["one", scene, character, mood, seconds, size, out] => {
            stage.select(Kind::Scene, Some(scene));
            stage.select(Kind::Character, Some(character));
            let mood = MOODS.iter().find(|(n, _)| n == mood).map(|m| m.1);
            let (w, h) = size.split_once('x').ok_or("size is WxH")?;
            let (w, h): (u16, u16) = (w.parse()?, h.parse()?);
            let mut image = blank(u32::from(w) * 8, u32::from(h) * 16);
            let buf = shot(
                &mut stage,
                (w, h),
                mood.unwrap_or_default(),
                seconds.parse()?,
            );
            paint(&mut image, &buf, 0, 0);
            image.save(out)?;
        }
        ["bench"] => {
            let area = Rect::new(0, 0, 160, 45);
            let mut buf = Buffer::empty(area);
            for scene in names(&stage, Kind::Scene) {
                stage.select(Kind::Scene, Some(&scene));
                let start = Instant::now();
                for frame in 0..600 {
                    let now = Duration::from_secs_f64(frame as f64 / 30.0);
                    stage.render(&mut buf, area, area, Mood::Dance, &audio(frame), now);
                }
                println!("{scene}: {:?} por cuadro", start.elapsed() / 600);
            }
        }
        ["check", dir] => {
            let checked = tuisonic_art::check(Path::new(dir), tuisonic_domain::Lang::Es);
            for warning in checked.warnings {
                println!("aviso: {warning}");
            }
            for e in checked.entries.iter().filter(|e| e.personal) {
                println!("personal: {:?} {}", e.kind, e.name);
            }
        }
        _ => return Err("usage: sheets <dir> | one … | bench | check <dir>".into()),
    }
    Ok(())
}
