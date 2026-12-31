//! Procedural weather and particles, a function of time and smoothed audio.

use std::f32::consts::TAU;

use crate::canvas::Canvas;
use crate::draw::Placement;
use crate::library::{Effect, Scene};
use crate::motion::Motion;
use crate::random::unit;

/// Drawing context shared by the effects.
pub(crate) struct Sky<'a> {
    pub(crate) scene: &'a Scene,
    pub(crate) place: Placement,
    pub(crate) motion: &'a Motion,
    /// Side in canvas pixels of a pixel of the scene, which the effects share.
    pub(crate) unit: i32,
}

/// The canvas seen in blocks of `unit` pixels, in step with those of the scene.
struct Blocks<'a> {
    canvas: &'a mut Canvas,
    unit: i32,
    /// Canvas position of the first block, at most `unit - 1` pixels outside.
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl<'a> Blocks<'a> {
    fn new(canvas: &'a mut Canvas, unit: i32, place: &Placement) -> Self {
        let unit = unit.max(1);
        let first = |at: i32| match at.rem_euclid(unit) {
            0 => 0,
            rest => rest - unit,
        };
        let (x, y) = (first(place.x), first(place.y));
        let (width, height) = (canvas.width - x, canvas.height - y);
        Self {
            unit,
            x,
            y,
            width: (width + unit - 1) / unit,
            height: (height + unit - 1) / unit,
            canvas,
        }
    }

    /// Canvas position of a block.
    fn at(&self, x: i32, y: i32) -> (i32, i32) {
        (self.x + x * self.unit, self.y + y * self.unit)
    }

    /// The row of blocks that holds a canvas row.
    fn row(&self, y: i32) -> i32 {
        (y - self.y).div_euclid(self.unit)
    }

    /// Whether anything is drawn in a block.
    fn is_drawn(&self, x: i32, y: i32) -> bool {
        let (x, y) = self.at(x, y);
        self.canvas.get(x.max(0), y.max(0))[3] > 0
    }

    fn blend(&mut self, x: i32, y: i32, colour: [u8; 3], amount: f32) {
        let (x, y) = self.at(x, y);
        for j in 0..self.unit {
            for i in 0..self.unit {
                self.canvas.blend(x + i, y + j, colour, amount);
            }
        }
    }
}

impl Sky<'_> {
    fn has(&self, effect: Effect) -> bool {
        self.scene.effects.contains(&effect)
    }

    fn is_sky(&self, canvas: &Blocks<'_>, x: i32, y: i32) -> bool {
        let (x, y) = canvas.at(x, y);
        self.place.is_sky(self.scene, x, y)
    }

    /// Particle count for one every `pixels` pixels.
    fn count(canvas: &Blocks<'_>, pixels: i32) -> u64 {
        ((canvas.width * canvas.height) / pixels) as u64
    }

    /// Effects that stay behind the character: stars and fog.
    pub(crate) fn behind(&self, canvas: &mut Canvas) {
        let canvas = &mut Blocks::new(canvas, self.unit, &self.place);
        if self.has(Effect::Stars) {
            self.stars(canvas);
        }
        if self.has(Effect::Fog) {
            self.fog(canvas);
        }
    }

    /// Effects in front of the character.
    pub(crate) fn in_front(&self, canvas: &mut Canvas) {
        let canvas = &mut Blocks::new(canvas, self.unit, &self.place);
        let storm = self.has(Effect::Storm);
        if self.has(Effect::Rain) || storm {
            self.rain(canvas);
        }
        if self.has(Effect::Snow) {
            self.snow(canvas);
        }
        if self.has(Effect::Embers) {
            self.embers(canvas);
        }
        if self.has(Effect::Fireflies) {
            self.fireflies(canvas);
        }
        if storm {
            self.lightning(canvas);
        }
    }

    fn stars(&self, canvas: &mut Blocks<'_>) {
        let now = self.motion.drift();
        for i in 0..Self::count(canvas, 170) {
            let x = (unit(i, 1) * canvas.width as f32) as i32;
            let y = (unit(i, 2) * canvas.height as f32 * 0.75) as i32;
            if !self.is_sky(canvas, x, y) {
                continue;
            }
            let twinkle = (now * (0.6 + unit(i, 3) * 1.8) + unit(i, 4) * TAU).sin() * 0.5 + 0.5;
            let bright = 0.25 + 0.5 * twinkle + 0.35 * self.motion.treble * unit(i, 5);
            canvas.blend(x, y, [235, 240, 255], bright);
            // A few big ones get a soft cross.
            if unit(i, 6) > 0.93 {
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    if self.is_sky(canvas, x + dx, y + dy) {
                        canvas.blend(x + dx, y + dy, [180, 195, 255], bright * twinkle * 0.45);
                    }
                }
            }
        }
    }

    fn fog(&self, canvas: &mut Blocks<'_>) {
        let now = self.motion.drift();
        let height = canvas.height as f32;
        // Three drifting bands near the bottom.
        for (band, (centre, speed)) in [(0.66, 2.5), (0.80, -4.0), (0.93, 6.0)]
            .into_iter()
            .enumerate()
        {
            let half = (height * 0.07).max(2.0);
            let mid = height * centre;
            for y in (mid - half) as i32..=(mid + half) as i32 {
                let fade = 1.0 - ((y as f32 - mid) / half).abs();
                for x in 0..canvas.width {
                    let u = x as f32 + now * speed;
                    let wave = (u * 0.06 + band as f32 * 2.0).sin() + (u * 0.017).sin();
                    let amount = (fade * (0.5 + 0.3 * wave)).clamp(0.0, 1.0) * 0.32;
                    // Stepped, to keep the look of pixel art.
                    let amount = (amount * 12.0).round() / 12.0;
                    if canvas.is_drawn(x, y) && amount > 0.0 {
                        canvas.blend(x, y, [150, 140, 190], amount);
                    }
                }
            }
        }
    }

    fn rain(&self, canvas: &mut Blocks<'_>) {
        let now = self.motion.drift();
        let drops = Self::count(canvas, 110) as f32 * (0.55 + 0.45 * self.motion.level);
        let height = canvas.height;
        let ground = self
            .place
            .ground(self.scene)
            .map(|row| canvas.row(row))
            .unwrap_or(height - 3)
            .clamp(0, height - 1);
        for i in 0..drops as u64 {
            // Drops land at several depths, between the ground and the bottom.
            let floor = ground + (unit(i, 3) * (height - ground) as f32) as i32;
            let speed = 55.0 + unit(i, 1) * 35.0;
            let span = floor as f32 + 14.0;
            let travelled = now * speed + unit(i, 2) * span;
            let cycle = (travelled / span) as u64;
            let fallen = (travelled % span) as i32;
            let x0 = (unit(i, 10 + cycle) * (canvas.width + 20) as f32) as i32;
            let x = x0 - fallen / 5;
            if fallen < floor {
                let length = 2 + (unit(i, 4) * 2.5) as i32;
                for t in 0..length {
                    let strength = 0.55 - t as f32 * 0.12;
                    canvas.blend(x + t / 3, fallen - t, [160, 195, 255], strength);
                }
            } else {
                let age = fallen - floor;
                let x = x0 - floor / 5;
                let spread = 1 + age / 5;
                let lift = i32::from(age < 7);
                for side in [-spread, spread] {
                    canvas.blend(
                        x + side,
                        floor - lift,
                        [190, 215, 255],
                        0.55 - age as f32 * 0.035,
                    );
                }
            }
        }
    }

    fn snow(&self, canvas: &mut Blocks<'_>) {
        let now = self.motion.drift();
        let span = canvas.height as f32 + 4.0;
        let wind = self.motion.bass * 6.0;
        for i in 0..Self::count(canvas, 120) {
            let near = unit(i, 3);
            let y = (now * (5.0 + near * 9.0) + unit(i, 2) * span) % span - 2.0;
            let sway = (now * (0.5 + unit(i, 4)) + unit(i, 5) * TAU).sin() * (2.0 + wind);
            let x = (unit(i, 1) * canvas.width as f32 + sway) as i32;
            canvas.blend(x, y as i32, [240, 245, 255], 0.45 + 0.5 * near);
            if near > 0.92 {
                canvas.blend(x + 1, y as i32, [240, 245, 255], 0.7);
            }
        }
    }

    fn embers(&self, canvas: &mut Blocks<'_>) {
        let now = self.motion.drift();
        let height = canvas.height as f32;
        let total = Self::count(canvas, 220) as f32 * (0.4 + 0.6 * self.motion.bass);
        for i in 0..total as u64 {
            let span = height * (0.3 + unit(i, 3) * 0.5);
            let rise = (now * (5.0 + unit(i, 1) * 10.0) + unit(i, 2) * span) % span;
            let age = rise / span;
            let sway = (now * 1.7 + unit(i, 4) * TAU).sin() * 2.5;
            let x = (unit(i, 5) * canvas.width as f32 + sway) as i32;
            let green = (200.0 - 150.0 * age) as u8;
            canvas.blend(x, (height - 1.0 - rise) as i32, [255, green, 40], 1.0 - age);
        }
    }

    fn fireflies(&self, canvas: &mut Blocks<'_>) {
        let now = self.motion.drift();
        let (w, h) = (canvas.width as f32, canvas.height as f32);
        for i in 0..Self::count(canvas, 600).max(3) {
            let phase = unit(i, 3) * TAU;
            let x = (unit(i, 1) * w + (now * (0.2 + unit(i, 4) * 0.4) + phase).sin() * 7.0) as i32;
            let y = (h * (0.45 + unit(i, 2) * 0.5) + (now * 0.5 + phase * 2.0).cos() * 4.0) as i32;
            let blink = (now * (0.7 + unit(i, 5)) + phase).sin().max(0.0);
            let glow = (blink * 0.6 + self.motion.pulse() * unit(i, 6)).min(1.0);
            if glow < 0.1 {
                continue;
            }
            canvas.blend(x, y, [235, 255, 130], 0.3 + 0.7 * glow);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                canvas.blend(x + dx, y + dy, [170, 220, 80], glow * 0.3);
            }
        }
    }

    /// A soft glow over the scene, never a white flash.
    fn lightning(&self, canvas: &mut Blocks<'_>) {
        let Some(flash) = self.motion.flash.filter(|_| !self.motion.calm) else {
            return;
        };
        let age = (self.motion.now - flash) as f32;
        if !(0.0..0.6).contains(&age) {
            return;
        }
        // Rises and fades gently.
        let strength = 0.22 * (age / 0.08).min(1.0) * (1.0 - age / 0.6);
        for y in 0..canvas.height {
            let fade = 1.0 - 0.6 * y as f32 / canvas.height as f32;
            for x in 0..canvas.width {
                if canvas.is_drawn(x, y) {
                    canvas.blend(x, y, [185, 195, 255], strength * fade);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
