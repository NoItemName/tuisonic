//! Composition of scene, character and marks on the canvas.

use crate::Mood;
use crate::canvas::Canvas;
use crate::library::{Anim, Character, React, Scene};
use crate::motion::Motion;
use crate::random::unit;
use crate::scale::Cache;

/// The size a `width` × `height` scene takes on a canvas. It fits the canvas
/// height, keeping its aspect ratio. A canvas much wider than that would smear
/// the edge columns over the sides, so there the scene grows to cover the
/// width, up to its full size and while 60 % of its height stays visible.
pub(crate) fn scene_size((width, height): (u32, u32), canvas: &Canvas) -> (u32, u32) {
    let (width, height) = (u64::from(width.max(1)), u64::from(height.max(1)));
    let (room_w, room_h) = (canvas.width.max(1) as u64, canvas.height.max(1) as u64);
    let cover = (room_w * height / width).min(height).min(room_h * 10 / 6);
    let tall = room_h.max(cover);
    ((width * tall).div_ceil(height) as u32, tall as u32)
}

/// Where a scene, already resized, lands on the canvas.
#[derive(Clone, Copy)]
pub(crate) struct Placement {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    height: i32,
}

impl Placement {
    /// Anchors the scene bottom centre.
    pub(crate) fn new(scene: &Scene, canvas: &Canvas) -> Self {
        let width = scene.background.width as i32;
        let height = scene.background.height as i32;
        Self {
            x: (canvas.width - width) / 2,
            y: canvas.height - height,
            width,
            height,
        }
    }

    /// Canvas row where the character stands.
    pub(crate) fn ground(&self, scene: &Scene) -> Option<i32> {
        scene.ground.map(|g| self.y + g as i32)
    }

    /// Whether a canvas pixel shows open sky.
    pub(crate) fn is_sky(&self, scene: &Scene, x: i32, y: i32) -> bool {
        if y < self.y {
            return true;
        }
        let sx = (x - self.x).clamp(0, self.width - 1) as usize;
        let sy = (y - self.y) as usize;
        let index = sy * scene.background.width as usize + sx;
        scene.open_sky.get(index).copied().unwrap_or(false)
    }

    /// Draws one layer, repeating its edge columns over the sides.
    fn layer(&self, canvas: &mut Canvas, layer: &Anim, now: f64, mix: impl Fn(i32) -> f32) {
        let frame = layer.frame_at(now);
        for y in self.y.max(0)..canvas.height.min(self.y + self.height) {
            for x in 0..canvas.width {
                let sx = (x - self.x).clamp(0, self.width - 1);
                let p = layer.pixel(frame, sx as u32, (y - self.y) as u32);
                if p[3] == 0 {
                    continue;
                }
                let amount = mix(sx);
                if amount >= 1.0 {
                    canvas.set(x, y, p);
                } else {
                    canvas.blend(x, y, [p[0], p[1], p[2]], amount);
                }
            }
        }
    }

    /// Sky, background and lights. `full_width` is that of the scene before it
    /// was resized.
    pub(crate) fn backdrop(
        &self,
        canvas: &mut Canvas,
        scene: &Scene,
        full_width: u32,
        motion: &Motion,
    ) {
        let [r, g, b] = scene.sky;
        for y in 0..self.y.min(canvas.height) {
            for x in 0..canvas.width {
                canvas.set(x, y, [r, g, b, 255]);
            }
        }
        self.layer(canvas, &scene.background, motion.now, |_| 1.0);
        if let Some(lights) = &scene.lights {
            let strength = match scene.react {
                React::Beat => 0.55 + 0.45 * motion.pulse(),
                React::Bass => 0.45 + 0.55 * motion.bass,
                React::Flicker | React::Steady => 1.0,
            };
            let flicker = matches!(scene.react, React::Flicker);
            let step = (motion.now * 9.0) as u64;
            self.layer(canvas, lights, motion.now, |sx| {
                if flicker {
                    // Each patch of columns flickers on its own.
                    let column = sx as u64 * u64::from(full_width) / self.width.max(1) as u64;
                    0.65 + 0.35 * unit(step, column / 8)
                } else {
                    strength
                }
            });
        }
    }

    pub(crate) fn foreground(&self, canvas: &mut Canvas, scene: &Scene, now: f64) {
        if let Some(layer) = &scene.foreground {
            self.layer(canvas, layer, now, |_| 1.0);
        }
    }
}

/// A rectangle in canvas pixels, right and bottom excluded.
#[derive(Clone, Copy)]
pub(crate) struct Bounds {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

/// Resized character strips, keyed by name, state and size.
pub(crate) type Figures = Cache<(String, Mood, u32, u32), Anim>;

/// The size of a `w` × `h` figure scaled by `scale` and then, keeping its
/// aspect ratio, shrunk to fit `room`. When that size is at least the source
/// size, it is snapped down to the largest whole multiple of the source that
/// fits, so every pixel stays a block of the same size on screen. Smaller
/// sizes are kept as they are.
fn figure_size((w, h): (u32, u32), scale: (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let by = |v: u32| (v * scale.0 + scale.1 / 2) / scale.1.max(1);
    let (tw, th) = (by(w).max(1), by(h).max(1));
    let (tw, th) = if tw <= room.0 && th <= room.1 {
        (tw, th)
    } else if u64::from(tw) * u64::from(room.1) > u64::from(th) * u64::from(room.0) {
        (room.0, (th * room.0 / tw).max(1))
    } else {
        ((tw * room.1 / th).max(1), room.1)
    };
    let k = (tw / w.max(1)).min(th / h.max(1));
    if k >= 1 { (w * k, h * k) } else { (tw, th) }
}

/// Draws the character inside `bounds`, standing on `ground` when it can, at
/// the scale of the scene (resized height over full height).
#[allow(clippy::too_many_arguments)]
pub(crate) fn character(
    canvas: &mut Canvas,
    figures: &mut Figures,
    (name, art): (&str, &Character),
    bounds: Bounds,
    ground: Option<i32>,
    scale: (u32, u32),
    mood: Mood,
    motion: &Motion,
) {
    let fallbacks: &[Mood] = match mood {
        Mood::Happy => &[Mood::Happy, Mood::Dance, Mood::Idle],
        Mood::Idle => &[Mood::Idle],
        Mood::Dance => &[Mood::Dance, Mood::Idle],
        Mood::Sleep => &[Mood::Sleep, Mood::Idle],
        Mood::Offline => &[Mood::Offline, Mood::Idle],
        Mood::Search => &[Mood::Search, Mood::Idle],
    };
    let Some((used, anim)) = fallbacks.iter().find_map(|&m| Some((m, art.state(m)?))) else {
        return;
    };
    let (room_w, room_h) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
    if room_w <= 0 || room_h <= 0 {
        return;
    }
    let (width, height) = figure_size(
        (anim.width, anim.height),
        scale,
        (room_w as u32, room_h as u32),
    );
    let full_height = anim.height.max(1) as i32;
    let anim = figures.get(
        |k| k.0 == name && (k.1, k.2, k.3) == (used, width, height),
        || {
            let key = (name.to_owned(), used, width, height);
            (key, anim.resized_sharp(width, height))
        },
    );
    let (w, h) = (width as i32, height as i32);
    // The ground counts only if at least half of the figure fits above it.
    let feet = ground
        .map(|g| g + 1)
        .filter(|&f| f <= bounds.bottom && (f - bounds.top) * 2 >= room_h.min(h))
        .unwrap_or(bounds.bottom);

    let dancing = matches!(mood, Mood::Dance | Mood::Happy);
    let position = motion.beat_position();
    let frame = if used == Mood::Dance {
        let phase = (position / f64::from(anim.beats)).fract();
        (phase * f64::from(anim.frames)) as u32
    } else {
        anim.frame_at(motion.now)
    };
    let hop = if dancing && used == Mood::Idle && !motion.calm {
        // Three pixels of the full-size figure.
        ((position.fract() * std::f64::consts::PI).sin() * 3.0).round() as i32 * h / full_height
    } else {
        0
    };
    let grey = mood == Mood::Offline && used != Mood::Offline;

    let left = bounds.left + (room_w - w) / 2;
    let top = feet - h - hop;
    for y in 0..h {
        for x in 0..w {
            let mut p = anim.pixel(frame, x as u32, y as u32);
            if grey {
                let l = ((u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10) as u8;
                p = [l, l, l, p[3]];
            }
            canvas.set(left + x, top + y, p);
        }
    }

    match mood {
        Mood::Sleep => snore(canvas, left + w * 3 / 4, top + h / 4, motion.now),
        Mood::Search => {
            let bob = (motion.now * 2.0).sin().round() as i32;
            glyph(
                canvas,
                left + w - 2,
                top - 4 + bob,
                &MAGNIFIER,
                [255, 224, 130],
            );
        }
        _ => {}
    }
}

const BIG_Z: [&str; 5] = ["#####", "...#.", "..#..", ".#...", "#####"];
const SMALL_Z: [&str; 3] = ["###", ".#.", "###"];
const MAGNIFIER: [&str; 7] = [
    ".###...", "#...#..", "#...#..", "#...#..", ".###...", "....#..", ".....#.",
];

/// Three letters rising from the sleeper.
fn snore(canvas: &mut Canvas, x: i32, y: i32, now: f64) {
    for i in 0..3 {
        let t = (now / 3.0 + f64::from(i) / 3.0).fract();
        let dx = (t * 10.0) as i32 + (t * 9.0).sin().round() as i32;
        let dy = (t * 14.0) as i32;
        let rows: &[&str] = if t < 0.5 { &SMALL_Z } else { &BIG_Z };
        glyph(canvas, x + dx, y - dy, rows, [200, 220, 255]);
    }
}

/// A small mark with a dark shadow so that it reads on any background.
fn glyph(canvas: &mut Canvas, x: i32, y: i32, rows: &[&str], colour: [u8; 3]) {
    for (shift, [r, g, b]) in [(1, [20, 20, 40]), (0, colour)] {
        for (dy, row) in rows.iter().enumerate() {
            for (dx, c) in row.chars().enumerate() {
                if c == '#' {
                    canvas.set(x + dx as i32 + shift, y + dy as i32 + shift, [r, g, b, 255]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
