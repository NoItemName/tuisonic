//! Composition of scene, character and marks on the canvas.

use crate::Mood;
use crate::canvas::Canvas;
use crate::library::{Anim, Character, React, Scene};
use crate::motion::Motion;
use crate::random::unit;

/// Where a scene lands on the canvas.
#[derive(Clone, Copy)]
pub(crate) struct Placement {
    /// Downscale factor.
    pub(crate) k: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    height: i32,
}

impl Placement {
    /// Anchors the scene bottom centre, shrinking it when much of it would be
    /// lost.
    pub(crate) fn new(scene: &Scene, canvas: &Canvas) -> Self {
        let full = scene.background.height as i32;
        let k = (1..=3)
            .find(|&k| canvas.height * 10 >= (full / k) * 6)
            .unwrap_or(3);
        let width = (scene.background.width as i32 / k).max(1);
        let height = (full / k).max(1);
        Self {
            k: k as u32,
            x: (canvas.width - width) / 2,
            y: canvas.height - height,
            width,
            height,
        }
    }

    /// Canvas row where the character stands.
    pub(crate) fn ground(&self, scene: &Scene) -> Option<i32> {
        scene.ground.map(|g| self.y + (g / self.k) as i32)
    }

    /// Whether a canvas pixel shows open sky.
    pub(crate) fn is_sky(&self, scene: &Scene, x: i32, y: i32) -> bool {
        if y < self.y {
            return true;
        }
        let sx = (x - self.x).clamp(0, self.width - 1) as usize * self.k as usize;
        let sy = (y - self.y) as usize * self.k as usize;
        let index = sy * scene.background.width as usize + sx;
        scene.open_sky.get(index).copied().unwrap_or(false)
    }

    /// Draws one layer, repeating its edge columns over the sides.
    fn layer(&self, canvas: &mut Canvas, layer: &Anim, now: f64, mix: impl Fn(i32) -> f32) {
        let frame = layer.frame_at(now);
        for y in self.y.max(0)..canvas.height.min(self.y + self.height) {
            for x in 0..canvas.width {
                let sx = (x - self.x).clamp(0, self.width - 1);
                let p = layer.shrunk(frame, sx as u32, (y - self.y) as u32, self.k);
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

    /// Sky, background and lights.
    pub(crate) fn backdrop(&self, canvas: &mut Canvas, scene: &Scene, motion: &Motion) {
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
                    0.65 + 0.35 * unit(step, (sx as u64 * u64::from(self.k)) / 8)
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

/// Draws the character inside `bounds`, standing on `ground` when it can.
pub(crate) fn character(
    canvas: &mut Canvas,
    art: &Character,
    bounds: Bounds,
    ground: Option<i32>,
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
    let (w, h) = (anim.width as i32, anim.height as i32);
    // The ground counts only if at least half of the figure fits above it.
    let feet = ground
        .map(|g| g + 1)
        .filter(|&f| f <= bounds.bottom && (f - bounds.top) * 2 >= room_h.min(h));
    let k = (1..=8)
        .find(|k| w / k <= room_w && h / k <= room_h)
        .unwrap_or(8);
    let (w, h) = (w / k, h / k);
    let feet = feet.unwrap_or(bounds.bottom);

    let dancing = matches!(mood, Mood::Dance | Mood::Happy);
    let position = motion.beat_position();
    let frame = if used == Mood::Dance {
        let phase = (position / f64::from(anim.beats)).fract();
        (phase * f64::from(anim.frames)) as u32
    } else {
        anim.frame_at(motion.now)
    };
    let hop = if dancing && used == Mood::Idle && !motion.calm {
        ((position.fract() * std::f64::consts::PI).sin() * 3.0).round() as i32 / k
    } else {
        0
    };
    let grey = mood == Mood::Offline && used != Mood::Offline;

    let left = bounds.left + (room_w - w) / 2;
    let top = feet - h - hop;
    for y in 0..h {
        for x in 0..w {
            let mut p = anim.shrunk(frame, x as u32, y as u32, k as u32);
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
