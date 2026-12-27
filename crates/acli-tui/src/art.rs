//! Cover art: decoding, accent colour, cache and the half block fallback.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

use image::{Rgb, RgbImage, imageops, imageops::FilterType};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};

/// Entries kept in memory.
const CAPACITY: usize = 16;
const COLOURS: usize = 16;
/// Pixels per side asked from the server and kept in memory.
pub(crate) const SIDE: u32 = 600;

/// A decoded cover.
pub(crate) struct Art {
    /// The picture, shared with the encoding thread.
    pub(crate) full: Arc<RgbImage>,
    smooth: Option<RgbImage>,
    /// Vivid colour of the cover.
    pub(crate) accent: Rgb<u8>,
}

impl Art {
    fn new(full: RgbImage) -> Self {
        let small = imageops::resize(&full, 32, 32, FilterType::Triangle);
        Self {
            accent: accent(&palette(&small)),
            full: Arc::new(full),
            smooth: None,
        }
    }

    /// Decodes JPEG or PNG bytes. CPU heavy: call off the UI thread.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let img = image::load_from_memory(bytes).ok()?;
        let img = if img.width() > SIDE || img.height() > SIDE {
            img.thumbnail(SIDE, SIDE)
        } else {
            img
        };
        Some(Self::new(img.to_rgb8()))
    }

    /// A symmetric pattern derived from `seed`, for albums without cover.
    pub(crate) fn pattern(seed: &str) -> Self {
        let mut hasher = DefaultHasher::new();
        seed.hash(&mut hasher);
        let mut bits = hasher.finish() | 1;
        let hue = (bits % 360) as f32;
        let colours = [
            hsv(hue, 0.55, 0.22),
            hsv(hue, 0.6, 0.85),
            hsv(hue + 40.0, 0.5, 0.6),
        ];
        let mut cells = [[0usize; 8]; 8];
        for row in &mut cells {
            for cell in row.iter_mut().take(4) {
                bits ^= bits << 13;
                bits ^= bits >> 7;
                bits ^= bits << 17;
                *cell = [0, 0, 1, 2][(bits % 4) as usize];
            }
            for x in 4..8 {
                row[x] = row[7 - x];
            }
        }
        let full = RgbImage::from_fn(512, 512, |x, y| {
            colours[cells[(y / 64) as usize][(x / 64) as usize]]
        });
        Self::new(full)
    }

    /// Draws the cover as large as fits in `area`, two square pixels per cell.
    pub(crate) fn draw(&mut self, buf: &mut Buffer, area: Rect) {
        let side = u32::from(area.width).min(u32::from(area.height) * 2) & !1;
        if side < 4 {
            return;
        }
        if self.smooth.as_ref().is_none_or(|i| i.width() != side) {
            self.smooth = Some(imageops::resize(
                &*self.full,
                side,
                side,
                FilterType::Triangle,
            ));
        }
        if let Some(img) = &self.smooth {
            blit(buf, area, img, side);
        }
    }
}

/// Draws `img` scaled by nearest neighbour to `side` pixels, centred.
fn blit(buf: &mut Buffer, area: Rect, img: &RgbImage, side: u32) {
    let left = area.x + area.width.saturating_sub(side as u16) / 2;
    let pixel = |x: u32, y: u32| {
        let p = img.get_pixel(x * img.width() / side, y * img.height() / side);
        Color::Rgb(p[0], p[1], p[2])
    };
    for row in 0..side / 2 {
        for col in 0..side {
            if let Some(cell) = buf.cell_mut((left + col as u16, area.y + row as u16)) {
                cell.set_char('▀')
                    .set_fg(pixel(col, row * 2))
                    .set_bg(pixel(col, row * 2 + 1));
            }
        }
    }
}

/// Reduces the picture to a few colours by median cut, with their weights.
fn palette(img: &RgbImage) -> Vec<(Rgb<u8>, usize)> {
    let mut boxes: Vec<Vec<[u8; 3]>> = vec![img.pixels().map(|p| p.0).collect()];
    while boxes.len() < COLOURS {
        // Split the box with the widest channel.
        let widest = boxes
            .iter()
            .enumerate()
            .flat_map(|(i, b)| (0..3).map(move |c| (i, c, b)))
            .map(|(i, c, b)| {
                let max = b.iter().map(|p| p[c]).max().unwrap_or(0);
                let min = b.iter().map(|p| p[c]).min().unwrap_or(0);
                (max - min, i, c)
            })
            .max();
        let Some((range, i, channel)) = widest else {
            break;
        };
        if range < 8 {
            break;
        }
        boxes[i].sort_unstable_by_key(|p| p[channel]);
        let half = boxes[i].len() / 2;
        let upper = boxes[i].split_off(half);
        boxes.push(upper);
    }
    boxes
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let mean =
                |c: usize| (b.iter().map(|p| usize::from(p[c])).sum::<usize>() / b.len()) as u8;
            (Rgb([mean(0), mean(1), mean(2)]), b.len())
        })
        .collect()
}

/// The most colourful frequent palette entry, brightened to stay readable.
fn accent(palette: &[(Rgb<u8>, usize)]) -> Rgb<u8> {
    let score = |(c, n): &&(Rgb<u8>, usize)| {
        let max = u32::from(c.0.into_iter().max().unwrap_or(0));
        let min = u32::from(c.0.into_iter().min().unwrap_or(0));
        (max - min) * max * (*n as u32).isqrt()
    };
    let Some((c, _)) = palette.iter().max_by_key(score) else {
        return Rgb([137, 180, 250]);
    };
    let max = c.0.into_iter().max().unwrap_or(0).max(1);
    let lift = (230.0 / f32::from(max)).max(1.0);
    let mixed = |white: f32| {
        Rgb(c
            .0
            .map(|v| ((f32::from(v) * lift).min(255.0) * (1.0 - white) + 255.0 * white) as u8))
    };
    // Mixing with white keeps dark blues, and black, legible on the dark
    // background: as little as it takes.
    (2..10u8)
        .map(|tenths| mixed(f32::from(tenths) / 10.0))
        .find(|c| luminance(*c) >= LEGIBLE)
        .unwrap_or_else(|| mixed(1.0))
}

/// Relative luminance that gives a contrast of 3:1 on the background.
const LEGIBLE: f32 = 0.125;

fn luminance(c: Rgb<u8>) -> f32 {
    let [r, g, b] = c.0.map(|v| (f32::from(v) / 255.0).powf(2.2));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn hsv(hue: f32, saturation: f32, value: f32) -> Rgb<u8> {
    let channel = |n: f32| {
        let k = (n + hue / 60.0) % 6.0;
        let v = value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0);
        (v * 255.0) as u8
    };
    Rgb([channel(5.0), channel(3.0), channel(1.0)])
}

/// Least recently used covers; `None` while one is being fetched.
#[derive(Default)]
pub(crate) struct Cache {
    entries: Vec<(String, Option<Art>)>,
}

impl Cache {
    /// Whether the key is cached or in flight.
    pub(crate) fn contains(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// Stores an entry as the most recently used.
    pub(crate) fn put(&mut self, key: String, art: Option<Art>) {
        self.entries.retain(|(k, _)| *k != key);
        self.entries.push((key, art));
        if self.entries.len() > CAPACITY {
            self.entries.remove(0);
        }
    }

    /// Looks an entry up and marks it as used.
    pub(crate) fn get(&mut self, key: &str) -> Option<&mut Art> {
        let i = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(i);
        self.entries.push(entry);
        self.entries.last_mut()?.1.as_mut()
    }
}

#[cfg(test)]
mod tests;
