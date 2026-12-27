//! Cover art: decoding, pixel art conversion, cache and drawing.

use std::hash::{DefaultHasher, Hash, Hasher};

use image::{Rgb, RgbImage, imageops, imageops::FilterType};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};

/// Entries kept in memory.
const CAPACITY: usize = 50;
const COLOURS: usize = 16;

/// A decoded cover in the sizes the views need.
pub(crate) struct Art {
    full: RgbImage,
    pix48: RgbImage,
    pix32: RgbImage,
    pix16: RgbImage,
    smooth: Option<RgbImage>,
    /// Vivid colour of the cover.
    pub(crate) accent: Rgb<u8>,
}

impl Art {
    fn new(full: RgbImage) -> Self {
        let (pix32, palette) = pixelate(&full, 32);
        let (pix16, _) = pixelate(&full, 16);
        let (pix48, _) = pixelate(&full, 48);
        Self { accent: accent(&palette), full, pix48, pix32, pix16, smooth: None }
    }

    /// Decodes JPEG or PNG bytes. CPU heavy: call off the UI thread.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let img = image::load_from_memory(bytes).ok()?;
        Some(Self::new(img.thumbnail(256, 256).to_rgb8()))
    }

    /// A symmetric pattern derived from `seed`, for albums without cover.
    pub(crate) fn pattern(seed: &str) -> Self {
        let mut hasher = DefaultHasher::new();
        seed.hash(&mut hasher);
        let mut bits = hasher.finish() | 1;
        let hue = (bits % 360) as f32;
        let colours = [hsv(hue, 0.55, 0.22), hsv(hue, 0.6, 0.85), hsv(hue + 40.0, 0.5, 0.6)];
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
        let full = RgbImage::from_fn(64, 64, |x, y| {
            colours[cells[(y / 8) as usize][(x / 8) as usize]]
        });
        Self::new(full)
    }

    /// Draws the cover as large as fits in `area`, two square pixels per cell.
    pub(crate) fn draw(&mut self, buf: &mut Buffer, area: Rect, smooth: bool) {
        let side = u32::from(area.width).min(u32::from(area.height) * 2) & !1;
        if side < 4 {
            return;
        }
        if smooth {
            if self.smooth.as_ref().is_none_or(|i| i.width() != side) {
                self.smooth =
                    Some(imageops::resize(&self.full, side, side, FilterType::Triangle));
            }
            if let Some(img) = &self.smooth {
                blit(buf, area, img, side);
            }
        } else {
            let pixels = pixel_side(side);
            let img = if pixels >= 48 && pixels.is_multiple_of(48) {
                &self.pix48
            } else if pixels >= 32 {
                &self.pix32
            } else {
                &self.pix16
            };
            blit(buf, area, img, pixels);
        }
    }
}

/// Largest pixel art side within `limit`: an integer multiple of a source size.
pub(crate) fn pixel_side(limit: u32) -> u32 {
    let whole = (limit / 32 * 32).max(limit / 48 * 48);
    if whole > 0 { whole } else { limit.min(16) & !1 }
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
                cell.set_char('▀').set_fg(pixel(col, row * 2)).set_bg(pixel(col, row * 2 + 1));
            }
        }
    }
}

/// Downscales, reduces the palette by median cut and applies ordered dithering.
fn pixelate(full: &RgbImage, side: u32) -> (RgbImage, Vec<(Rgb<u8>, usize)>) {
    const BAYER: [[i16; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let mut img = imageops::resize(full, side, side, FilterType::Triangle);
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
        let Some((range, i, channel)) = widest else { break };
        if range < 8 {
            break;
        }
        boxes[i].sort_unstable_by_key(|p| p[channel]);
        let half = boxes[i].len() / 2;
        let upper = boxes[i].split_off(half);
        boxes.push(upper);
    }
    let palette: Vec<(Rgb<u8>, usize)> = boxes
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let mean =
                |c: usize| (b.iter().map(|p| usize::from(p[c])).sum::<usize>() / b.len()) as u8;
            (Rgb([mean(0), mean(1), mean(2)]), b.len())
        })
        .collect();
    for (x, y, p) in img.enumerate_pixels_mut() {
        let nudge = BAYER[(y % 4) as usize][(x % 4) as usize] - 8;
        let want = p.0.map(|v| (i16::from(v) + nudge).clamp(0, 255));
        let nearest = palette.iter().min_by_key(|(c, _)| {
            (0..3).map(|i| i32::from(want[i] - i16::from(c[i])).pow(2)).sum::<i32>()
        });
        if let Some((colour, _)) = nearest {
            *p = *colour;
        }
    }
    (img, palette)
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
    // Mixing with white keeps dark blues legible on the dark background.
    Rgb(c.0.map(|v| ((f32::from(v) * lift).min(255.0) * 0.8 + 255.0 * 0.2) as u8))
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
