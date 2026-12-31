//! The stage as a real picture, through the Kitty graphics protocol.
//!
//! A picture is sent whole, replacing the previous one, and shown by special
//! characters in the cells it covers, which stay the same from one frame to the
//! next. Anything drawn over those cells simply takes their place.
//! See <https://sw.kovidgoyal.net/kitty/graphics-protocol/>.

use std::{
    fmt::Write as _,
    io::{self, Write},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::{Compression, write::ZlibEncoder};
use ratatui::{
    buffer::{Buffer, Cell},
    layout::{Rect, Size},
    style::{Color, Modifier},
};
use tuisonic_art::Picture;

/// The character that stands for a piece of a picture.
const PLACEHOLDER: char = '\u{10EEEE}';
/// Most base64 text a single command may carry.
const CHUNK: usize = 4096;
/// Bytes a second that all the frames of a picture may take.
const RATE: f64 = 8_000_000.0;
/// Pictures on screen at once: the stage and the gallery's preview over it.
const SURFACES: usize = 2;

/// One place on screen that shows a picture.
struct Surface {
    /// Image id in the terminal, also written as the colour of the cells.
    id: u32,
    /// Size in cells of the picture the terminal holds.
    held: Option<Size>,
    /// The frame last given to encode.
    last: Option<Frame>,
    /// Encoded and still to send, with its size.
    ready: Option<(Size, String)>,
    /// A frame is being encoded.
    busy: bool,
    /// Raised to ignore what was asked for before.
    generation: u64,
    /// When the last frame was given to encode.
    asked: Duration,
    /// No other frame before this time, to hold the rate.
    next: Duration,
    /// What is on screen is not the latest frame.
    stale: bool,
    /// Drawn in the current frame.
    used: bool,
    /// Area and colour under the picture in the current frame.
    under: (Rect, Color),
}

/// A picture and how it is enlarged.
#[derive(Clone, PartialEq, Eq)]
struct Frame {
    size: Size,
    cell: (u32, u32),
    width: u32,
    scale: u32,
    pixels: Vec<[u8; 4]>,
}

/// A frame to encode on a background thread.
pub(crate) struct Job {
    surface: usize,
    generation: u64,
    id: u32,
    frame: Frame,
}

/// An encoded frame.
pub(crate) struct Encoded {
    surface: usize,
    generation: u64,
    size: Size,
    text: String,
    took: Duration,
}

impl Job {
    /// Enlarges, compresses and encodes. CPU heavy.
    pub(crate) fn run(self) -> Encoded {
        let start = Instant::now();
        let text = transmission(self.id, &self.frame).unwrap_or_default();
        Encoded {
            surface: self.surface,
            generation: self.generation,
            size: self.frame.size,
            text,
            took: start.elapsed(),
        }
    }
}

/// The commands that send `frame` as the image `id`, cut to its cells. Every
/// pixel becomes a block of the same size, so the terminal scales nothing.
fn transmission(id: u32, frame: &Frame) -> io::Result<String> {
    let columns = u32::from(frame.size.width);
    let rows = u32::from(frame.size.height);
    let (width, height) = (columns * frame.cell.0, rows * frame.cell.1);
    let opaque = frame.pixels.iter().all(|p| p[3] > 0);
    let depth = if opaque { 3 } else { 4 };
    let scale = frame.scale.max(1) as usize;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    let mut line = Vec::with_capacity(width as usize * depth);
    let mut left = height as usize;
    for row in frame.pixels.chunks(frame.width.max(1) as usize) {
        line.clear();
        for pixel in row {
            for _ in 0..scale {
                line.extend_from_slice(&pixel[..depth]);
            }
        }
        line.resize(width as usize * depth, 0);
        for _ in 0..scale.min(left) {
            encoder.write_all(&line)?;
        }
        left -= scale.min(left);
    }
    let data = STANDARD.encode(encoder.finish()?);
    let mut text = String::with_capacity(data.len() + data.len() / CHUNK * 16 + 128);
    let format = depth * 8;
    let _ = write!(
        text,
        "\x1b_Gq=2,a=t,i={id},f={format},o=z,s={width},v={height},"
    );
    let last = data.len().div_ceil(CHUNK).saturating_sub(1);
    for (i, start) in (0..data.len()).step_by(CHUNK).enumerate() {
        if i > 0 {
            text.push_str("\x1b_Gq=2,");
        }
        let chunk = &data[start..data.len().min(start + CHUNK)];
        let _ = write!(text, "m={};{chunk}\x1b\\", u8::from(i < last));
    }
    // Placed only once it is whole: Kitty looks for the cells to paint when
    // the placement comes, and over a slow link the data may still be on its
    // way. The placement has a number, so that each frame replaces the last.
    let _ = write!(
        text,
        "\x1b_Gq=2,a=p,U=1,i={id},p=1,c={columns},r={rows}\x1b\\"
    );
    Ok(text)
}

/// Shows the stage as pictures, a frame at a time.
pub(crate) struct Pictures {
    /// Size of a cell in screen pixels.
    pub(crate) cell: (u32, u32),
    surfaces: [Surface; SURFACES],
    jobs: Vec<Job>,
}

impl Pictures {
    /// For a terminal whose cells measure `cell` pixels.
    pub(crate) fn new(cell: (u32, u32)) -> Self {
        // Unlikely to meet the ids of the covers, which are random.
        let base = 0x0074_0000 | (std::process::id() & 0x7fff) << 1;
        Self {
            cell: (cell.0.max(1), cell.1.max(1)),
            surfaces: std::array::from_fn(|i| Surface {
                id: base + i as u32,
                held: None,
                last: None,
                ready: None,
                busy: false,
                generation: 0,
                asked: Duration::ZERO,
                next: Duration::ZERO,
                stale: false,
                used: false,
                under: (Rect::ZERO, Color::Reset),
            }),
            jobs: Vec::new(),
        }
    }

    /// Whether another picture of the size of `area` can be shown.
    pub(crate) fn takes(&self, area: Rect) -> bool {
        let most = DIACRITICS.len() as u16;
        !area.is_empty()
            && area.width <= most
            && area.height <= most
            && self.surfaces.iter().any(|s| !s.used)
    }

    /// Draws `picture` over `area`. Until the terminal holds a picture of that
    /// size, its colours stand in for it.
    pub(crate) fn draw(
        &mut self,
        buf: &mut Buffer,
        area: Rect,
        picture: &Picture<'_>,
        now: Duration,
    ) {
        let Some(index) = self.surfaces.iter().position(|s| !s.used) else {
            return;
        };
        let surface = &mut self.surfaces[index];
        surface.used = true;
        let size = Size::new(area.width, area.height);
        let same = surface.last.as_ref().is_some_and(|last| {
            last.size == size
                && last.cell == self.cell
                && (last.width, last.scale) == (picture.width, picture.scale)
                && last.pixels == picture.pixels
        });
        if same {
            surface.stale = false;
        } else if surface.busy || surface.ready.is_some() || now < surface.next {
            surface.stale = true;
        } else {
            let frame = Frame {
                size,
                cell: self.cell,
                width: picture.width,
                scale: picture.scale,
                pixels: picture.pixels.to_vec(),
            };
            surface.last = Some(frame.clone());
            surface.busy = true;
            surface.asked = now;
            surface.stale = false;
            self.jobs.push(Job {
                surface: index,
                generation: surface.generation,
                id: surface.id,
                frame,
            });
        }

        let ground = buf.cell((area.x, area.y)).map_or(Color::Reset, |c| c.bg);
        surface.under = (area, ground);
        let held = surface.held == Some(size);
        let [_, r, g, b] = surface.id.to_be_bytes();
        for y in 0..area.height {
            for x in 0..area.width {
                let Some(cell) = buf.cell_mut((area.x + x, area.y + y)) else {
                    continue;
                };
                let halves = halves(picture, self.cell, (x, y));
                if held {
                    // What is written over the picture takes this background.
                    if let Some(colour) = mix(halves) {
                        cell.bg = colour;
                    }
                    let mut symbol = String::with_capacity(12);
                    symbol.push(PLACEHOLDER);
                    symbol.push(DIACRITICS[usize::from(y)]);
                    symbol.push(DIACRITICS[usize::from(x)]);
                    cell.set_symbol(&symbol);
                    cell.fg = Color::Rgb(r, g, b);
                    cell.modifier = Modifier::empty();
                } else {
                    stand_in(cell, halves);
                }
            }
        }
    }

    /// Call once everything else is drawn. Cells that still show the picture
    /// go back to one background, or each frame would send all of them again.
    pub(crate) fn settle(&self, buf: &mut Buffer) {
        for (area, ground) in self.surfaces.iter().filter(|s| s.used).map(|s| s.under) {
            for at in area.intersection(buf.area).positions() {
                if let Some(cell) = buf.cell_mut(at)
                    && cell.symbol().starts_with(PLACEHOLDER)
                {
                    cell.bg = ground;
                }
            }
        }
    }

    /// Frames to encode in the background.
    pub(crate) fn jobs(&mut self) -> Vec<Job> {
        std::mem::take(&mut self.jobs)
    }

    /// Takes an encoded frame, to be sent before the next one is drawn.
    pub(crate) fn done(&mut self, encoded: Encoded) {
        let surface = &mut self.surfaces[encoded.surface.min(SURFACES - 1)];
        surface.busy = false;
        if encoded.generation != surface.generation || encoded.text.is_empty() {
            // Not wanted any more; whatever is there now is asked for anew.
            surface.last = None;
            return;
        }
        // At most half of one processor and `RATE` bytes a second.
        let rate = Duration::from_secs_f64(encoded.text.len() as f64 / RATE);
        surface.next = surface.asked + rate.max(encoded.took * 2);
        surface.ready = Some((encoded.size, encoded.text));
    }

    /// Something waits to be sent.
    pub(crate) fn has_ready(&self) -> bool {
        self.surfaces.iter().any(|s| s.ready.is_some())
    }

    /// Something is being encoded.
    pub(crate) fn busy(&self) -> bool {
        self.surfaces.iter().any(|s| s.busy)
    }

    /// The screen is behind the stage and needs drawing again.
    pub(crate) fn stale(&self) -> bool {
        self.surfaces.iter().any(|s| s.used && s.stale)
    }

    /// Starts a frame: sends what is ready.
    pub(crate) fn send(&mut self, out: &mut dyn Write) -> io::Result<()> {
        for surface in &mut self.surfaces {
            surface.used = false;
            let Some((size, text)) = surface.ready.take() else {
                continue;
            };
            let start = Instant::now();
            out.write_all(text.as_bytes())?;
            out.flush()?;
            surface.held = Some(size);
            // A terminal slow to read holds everything up: leave it time.
            surface.next = surface.next.max(surface.asked + start.elapsed() * 4);
        }
        Ok(())
    }

    /// Ends a frame: frees the pictures that are not on screen any more.
    pub(crate) fn sweep(&mut self, out: &mut dyn Write) {
        for surface in self.surfaces.iter_mut().filter(|s| !s.used) {
            surface.free(out);
        }
    }

    /// Frees everything in the terminal.
    pub(crate) fn clear(&mut self, out: &mut dyn Write) {
        for surface in &mut self.surfaces {
            surface.free(out);
        }
    }

    /// The terminal changed size, and maybe that of its cells: everything is
    /// sent again.
    pub(crate) fn resized(&mut self, cell: Option<(u32, u32)>) {
        self.cell = cell.unwrap_or(self.cell);
        for surface in &mut self.surfaces {
            surface.last = None;
            surface.next = Duration::ZERO;
        }
    }
}

impl Surface {
    fn free(&mut self, out: &mut dyn Write) {
        if self.held.take().is_some() {
            let _ = write!(out, "\x1b_Gq=2,a=d,d=I,i={}\x1b\\", self.id);
            let _ = out.flush();
        }
        if self.last.take().is_some() {
            self.generation += 1;
        }
        self.ready = None;
        self.stale = false;
        self.next = Duration::ZERO;
    }
}

/// The mean colours of the upper and lower half of a cell of `picture`; `None`
/// for one that is mostly clear.
fn halves(picture: &Picture<'_>, cell: (u32, u32), (x, y): (u16, u16)) -> [Option<[u8; 3]>; 2] {
    let scale = picture.scale.max(1);
    // The pixels under `from..to` of the screen, at least one.
    let span = |from: u32, to: u32, limit: u32| {
        let first = (from / scale).min(limit.saturating_sub(1));
        first..to.div_ceil(scale).clamp(first + 1, limit.max(first + 1))
    };
    let (left, top) = (u32::from(x) * cell.0, u32::from(y) * cell.1);
    let middle = top + cell.1 / 2;
    [(top, middle), (middle, top + cell.1)].map(|(from, to)| {
        let (mut sum, mut opaque, mut total) = ([0u32; 3], 0, 0);
        for py in span(from, to, picture.height) {
            for px in span(left, left + cell.0, picture.width) {
                let index = (py * picture.width + px) as usize;
                let pixel = picture.pixels.get(index).copied().unwrap_or_default();
                total += 1;
                if pixel[3] > 0 {
                    opaque += 1;
                    for (s, v) in sum.iter_mut().zip(pixel) {
                        *s += u32::from(v);
                    }
                }
            }
        }
        (opaque > 0 && opaque * 2 >= total).then(|| sum.map(|s| (s / opaque) as u8))
    })
}

fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::Rgb(r, g, b)
}

/// One colour for both halves of a cell.
fn mix(halves: [Option<[u8; 3]>; 2]) -> Option<Color> {
    let [top, bottom] = halves;
    let (top, bottom) = (top.or(bottom)?, bottom.or(top)?);
    let half = |i: usize| ((u16::from(top[i]) + u16::from(bottom[i])) / 2) as u8;
    Some(rgb([half(0), half(1), half(2)]))
}

/// A cell as half blocks, while there is no picture.
fn stand_in(cell: &mut Cell, halves: [Option<[u8; 3]>; 2]) {
    let (symbol, fg, bg) = match halves {
        [Some(top), Some(bottom)] => ("▀", top, Some(bottom)),
        [Some(top), None] => ("▀", top, None),
        [None, Some(bottom)] => ("▄", bottom, None),
        [None, None] => return,
    };
    cell.set_symbol(symbol);
    cell.fg = rgb(fg);
    cell.bg = bg.map_or(cell.bg, rgb);
    cell.modifier = Modifier::empty();
}

/// The size of a cell in a window of `columns` × `rows` cells and `width` ×
/// `height` pixels. The window may hold up to a cell more than fits, so where
/// several sizes are possible the one shaped most like the `known` one wins.
pub(crate) fn cell_size(
    (columns, rows): (u16, u16),
    (width, height): (u16, u16),
    known: (u32, u32),
) -> Option<(u32, u32)> {
    if columns == 0 || rows == 0 || width < columns || height < rows {
        return None;
    }
    let sizes = |pixels: u16, cells: u16| {
        let (pixels, cells) = (u32::from(pixels), u32::from(cells));
        let most = pixels / cells;
        (pixels / (cells + 1) + 1).min(most)..=most
    };
    // Some terminals count the margins around the cells too.
    let same = |pixels: u16, cells: u16, side: u32| {
        u32::from(pixels)
            .checked_sub(u32::from(cells) * side)
            .is_some_and(|spare| spare < 2 * side)
    };
    if same(width, columns, known.0) && same(height, rows, known.1) {
        return Some(known);
    }
    let wide = *sizes(width, columns).end();
    let ideal = f64::from(wide) * f64::from(known.1) / f64::from(known.0.max(1));
    let tall = sizes(height, rows).min_by(|a, b| {
        let off = |tall: u32| (f64::from(tall) - ideal).abs();
        off(*a).total_cmp(&off(*b))
    })?;
    Some((wide, tall))
}

/// The marks that number the rows and columns of a picture, in order, from
/// <https://sw.kovidgoyal.net/kitty/_downloads/rowcolumn-diacritics.txt>.
#[rustfmt::skip]
static DIACRITICS: [char; 297] = [
    '\u{305}', '\u{30D}', '\u{30E}', '\u{310}', '\u{312}', '\u{33D}', '\u{33E}', '\u{33F}',
    '\u{346}', '\u{34A}', '\u{34B}', '\u{34C}', '\u{350}', '\u{351}', '\u{352}', '\u{357}',
    '\u{35B}', '\u{363}', '\u{364}', '\u{365}', '\u{366}', '\u{367}', '\u{368}', '\u{369}',
    '\u{36A}', '\u{36B}', '\u{36C}', '\u{36D}', '\u{36E}', '\u{36F}', '\u{483}', '\u{484}',
    '\u{485}', '\u{486}', '\u{487}', '\u{592}', '\u{593}', '\u{594}', '\u{595}', '\u{597}',
    '\u{598}', '\u{599}', '\u{59C}', '\u{59D}', '\u{59E}', '\u{59F}', '\u{5A0}', '\u{5A1}',
    '\u{5A8}', '\u{5A9}', '\u{5AB}', '\u{5AC}', '\u{5AF}', '\u{5C4}', '\u{610}', '\u{611}',
    '\u{612}', '\u{613}', '\u{614}', '\u{615}', '\u{616}', '\u{617}', '\u{657}', '\u{658}',
    '\u{659}', '\u{65A}', '\u{65B}', '\u{65D}', '\u{65E}', '\u{6D6}', '\u{6D7}', '\u{6D8}',
    '\u{6D9}', '\u{6DA}', '\u{6DB}', '\u{6DC}', '\u{6DF}', '\u{6E0}', '\u{6E1}', '\u{6E2}',
    '\u{6E4}', '\u{6E7}', '\u{6E8}', '\u{6EB}', '\u{6EC}', '\u{730}', '\u{732}', '\u{733}',
    '\u{735}', '\u{736}', '\u{73A}', '\u{73D}', '\u{73F}', '\u{740}', '\u{741}', '\u{743}',
    '\u{745}', '\u{747}', '\u{749}', '\u{74A}', '\u{7EB}', '\u{7EC}', '\u{7ED}', '\u{7EE}',
    '\u{7EF}', '\u{7F0}', '\u{7F1}', '\u{7F3}', '\u{816}', '\u{817}', '\u{818}', '\u{819}',
    '\u{81B}', '\u{81C}', '\u{81D}', '\u{81E}', '\u{81F}', '\u{820}', '\u{821}', '\u{822}',
    '\u{823}', '\u{825}', '\u{826}', '\u{827}', '\u{829}', '\u{82A}', '\u{82B}', '\u{82C}',
    '\u{82D}', '\u{951}', '\u{953}', '\u{954}', '\u{F82}', '\u{F83}', '\u{F86}', '\u{F87}',
    '\u{135D}', '\u{135E}', '\u{135F}', '\u{17DD}', '\u{193A}', '\u{1A17}', '\u{1A75}', '\u{1A76}',
    '\u{1A77}', '\u{1A78}', '\u{1A79}', '\u{1A7A}', '\u{1A7B}', '\u{1A7C}', '\u{1B6B}', '\u{1B6D}',
    '\u{1B6E}', '\u{1B6F}', '\u{1B70}', '\u{1B71}', '\u{1B72}', '\u{1B73}', '\u{1CD0}', '\u{1CD1}',
    '\u{1CD2}', '\u{1CDA}', '\u{1CDB}', '\u{1CE0}', '\u{1DC0}', '\u{1DC1}', '\u{1DC3}', '\u{1DC4}',
    '\u{1DC5}', '\u{1DC6}', '\u{1DC7}', '\u{1DC8}', '\u{1DC9}', '\u{1DCB}', '\u{1DCC}', '\u{1DD1}',
    '\u{1DD2}', '\u{1DD3}', '\u{1DD4}', '\u{1DD5}', '\u{1DD6}', '\u{1DD7}', '\u{1DD8}', '\u{1DD9}',
    '\u{1DDA}', '\u{1DDB}', '\u{1DDC}', '\u{1DDD}', '\u{1DDE}', '\u{1DDF}', '\u{1DE0}', '\u{1DE1}',
    '\u{1DE2}', '\u{1DE3}', '\u{1DE4}', '\u{1DE5}', '\u{1DE6}', '\u{1DFE}', '\u{20D0}', '\u{20D1}',
    '\u{20D4}', '\u{20D5}', '\u{20D6}', '\u{20D7}', '\u{20DB}', '\u{20DC}', '\u{20E1}', '\u{20E7}',
    '\u{20E9}', '\u{20F0}', '\u{2CEF}', '\u{2CF0}', '\u{2CF1}', '\u{2DE0}', '\u{2DE1}', '\u{2DE2}',
    '\u{2DE3}', '\u{2DE4}', '\u{2DE5}', '\u{2DE6}', '\u{2DE7}', '\u{2DE8}', '\u{2DE9}', '\u{2DEA}',
    '\u{2DEB}', '\u{2DEC}', '\u{2DED}', '\u{2DEE}', '\u{2DEF}', '\u{2DF0}', '\u{2DF1}', '\u{2DF2}',
    '\u{2DF3}', '\u{2DF4}', '\u{2DF5}', '\u{2DF6}', '\u{2DF7}', '\u{2DF8}', '\u{2DF9}', '\u{2DFA}',
    '\u{2DFB}', '\u{2DFC}', '\u{2DFD}', '\u{2DFE}', '\u{2DFF}', '\u{A66F}', '\u{A67C}', '\u{A67D}',
    '\u{A6F0}', '\u{A6F1}', '\u{A8E0}', '\u{A8E1}', '\u{A8E2}', '\u{A8E3}', '\u{A8E4}', '\u{A8E5}',
    '\u{A8E6}', '\u{A8E7}', '\u{A8E8}', '\u{A8E9}', '\u{A8EA}', '\u{A8EB}', '\u{A8EC}', '\u{A8ED}',
    '\u{A8EE}', '\u{A8EF}', '\u{A8F0}', '\u{A8F1}', '\u{AAB0}', '\u{AAB2}', '\u{AAB3}', '\u{AAB7}',
    '\u{AAB8}', '\u{AABE}', '\u{AABF}', '\u{AAC1}', '\u{FE20}', '\u{FE21}', '\u{FE22}', '\u{FE23}',
    '\u{FE24}', '\u{FE25}', '\u{FE26}', '\u{10A0F}', '\u{10A38}', '\u{1D185}', '\u{1D186}', '\u{1D187}',
    '\u{1D188}', '\u{1D189}', '\u{1D1AA}', '\u{1D1AB}', '\u{1D1AC}', '\u{1D1AD}', '\u{1D242}', '\u{1D243}',
    '\u{1D244}',
];

#[cfg(test)]
mod tests;
