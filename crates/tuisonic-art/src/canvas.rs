//! RGBA pixel canvas, two pixels per terminal cell.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

/// Pixels of the drawing area; alpha 0 lets the terminal show through.
#[derive(Debug, Default)]
pub(crate) struct Canvas {
    pub(crate) width: i32,
    pub(crate) height: i32,
    pixels: Vec<[u8; 4]>,
}

impl Canvas {
    /// Empties the canvas and resizes it, keeping the allocation.
    pub(crate) fn reset(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
        self.pixels.clear();
        self.pixels.resize((width * height) as usize, [0; 4]);
    }

    /// The pixels, row by row.
    pub(crate) fn pixels(&self) -> &[[u8; 4]] {
        &self.pixels
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.width && y < self.height)
            .then(|| (y * self.width + x) as usize)
    }

    pub(crate) fn get(&self, x: i32, y: i32) -> [u8; 4] {
        self.index(x, y)
            .and_then(|i| self.pixels.get(i))
            .copied()
            .unwrap_or_default()
    }

    /// Writes an opaque pixel; transparent ones are ignored.
    pub(crate) fn set(&mut self, x: i32, y: i32, pixel: [u8; 4]) {
        if pixel[3] > 0
            && let Some(i) = self.index(x, y)
            && let Some(p) = self.pixels.get_mut(i)
        {
            *p = pixel;
        }
    }

    /// Mixes a colour over a pixel. Over a transparent one, only a strong
    /// colour is drawn.
    pub(crate) fn blend(&mut self, x: i32, y: i32, colour: [u8; 3], amount: f32) {
        let Some(p) = self.index(x, y).and_then(|i| self.pixels.get_mut(i)) else {
            return;
        };
        if p[3] == 0 {
            if amount >= 0.5 {
                *p = [colour[0], colour[1], colour[2], 255];
            }
            return;
        }
        let amount = amount.clamp(0.0, 1.0);
        for (old, new) in p.iter_mut().zip(colour) {
            *old = (f32::from(*old) + (f32::from(new) - f32::from(*old)) * amount) as u8;
        }
    }

    /// Writes the pixels as half-block cells.
    pub(crate) fn flush(&self, buf: &mut Buffer, area: Rect) {
        let visible = area.intersection(buf.area);
        for y in visible.top()..visible.bottom() {
            for x in visible.left()..visible.right() {
                let (cx, cy) = (i32::from(x - area.x), i32::from(y - area.y) * 2);
                let (top, bottom) = (self.get(cx, cy), self.get(cx, cy + 1));
                // Inside the intersection with the buffer, so always in range.
                let cell = &mut buf[(x, y)];
                let rgb = |p: [u8; 4]| Color::Rgb(p[0], p[1], p[2]);
                let (symbol, fg, bg) = match (top[3] > 0, bottom[3] > 0) {
                    (true, true) => ("▀", rgb(top), rgb(bottom)),
                    (true, false) => ("▀", rgb(top), cell.bg),
                    (false, true) => ("▄", rgb(bottom), cell.bg),
                    (false, false) => continue,
                };
                cell.set_symbol(symbol);
                cell.fg = fg;
                cell.bg = bg;
                cell.modifier = Modifier::empty();
            }
        }
    }
}
