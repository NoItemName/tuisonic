//! The real cover through the terminal's graphics protocol, encoded off the UI
//! thread and sent only once per cover and size.

use std::{io::Write, sync::Arc};

use image::{DynamicImage, RgbImage};
use ratatui::{
    buffer::Buffer,
    layout::{Rect, Size},
    widgets::Widget,
};
use ratatui_image::{
    FilterType, Image, Resize,
    picker::{Picker, ProtocolType, cap_parser::QueryStdioOptions},
    protocol::Protocol,
};

use crate::art::Art;

/// Encoded covers kept, so switching views does not send them again.
const KEPT: usize = 4;
/// How long the terminal has to answer the capability query.
const QUERY_MS: i32 = 800;

struct Entry {
    key: String,
    size: Size,
    /// `None` while encoding, or if it failed.
    protocol: Option<Protocol>,
    /// Image id of the Kitty protocol, known once sent.
    id: Option<u32>,
}

/// A cover to encode on a background thread.
pub(crate) struct Job {
    picker: Picker,
    image: Arc<RgbImage>,
    /// Cover key.
    pub(crate) key: String,
    /// Area in cells.
    pub(crate) size: Size,
}

impl Job {
    /// Resizes and encodes. CPU heavy.
    pub(crate) fn run(self) -> (String, Size, Option<Protocol>) {
        let image = DynamicImage::ImageRgb8((*self.image).clone());
        let resize = Resize::Scale(Some(FilterType::Triangle));
        let protocol = self.picker.new_protocol(image, self.size, resize).ok();
        (self.key, self.size, protocol)
    }
}

/// Graphics support of the terminal and the covers already encoded.
#[derive(Default)]
pub(crate) struct Graphics {
    picker: Option<Picker>,
    entries: Vec<Entry>,
    job: Option<Job>,
    /// What the last frame showed.
    pub(crate) shown: Option<(String, Rect)>,
}

impl Graphics {
    /// Asks the terminal what it supports. Call in the alternate screen, before
    /// reading events.
    pub(crate) fn query() -> Self {
        let options = QueryStdioOptions {
            timeout_ms: QUERY_MS,
            ..QueryStdioOptions::default()
        };
        let picker = Picker::from_query_stdio_with_options(options)
            .ok()
            .filter(|p| p.protocol_type() != ProtocolType::Halfblocks);
        Self {
            picker,
            ..Self::default()
        }
    }

    /// Whether images must be repainted by clearing the screen when they move.
    pub(crate) fn needs_clear(&self) -> bool {
        self.picker
            .as_ref()
            .is_some_and(|p| p.protocol_type() != ProtocolType::Kitty)
    }

    /// Rows of a square picture `cols` wide.
    pub(crate) fn rows(&self, cols: u16) -> u16 {
        match &self.picker {
            Some(p) => {
                let font = p.font_size();
                (u32::from(cols) * u32::from(font.width)).div_ceil(u32::from(font.height.max(1)))
                    as u16
            }
            None => cols / 2,
        }
    }

    /// Draws the cover in `area`; half blocks until, or unless, graphics work.
    pub(crate) fn draw(&mut self, buf: &mut Buffer, key: &str, art: &mut Art, area: Rect) {
        let Some(picker) = &self.picker else {
            return art.draw(buf, area);
        };
        if area.is_empty() {
            return;
        }
        let size = Size::new(area.width, area.height);
        let Some(i) = self
            .entries
            .iter()
            .position(|e| e.key == key && e.size == size)
        else {
            let (picker, image) = (picker.clone(), Arc::clone(&art.full));
            self.job = Some(Job {
                picker,
                image,
                key: key.into(),
                size,
            });
            return art.draw(buf, area);
        };
        // Most recently used last.
        let mut entry = self.entries.remove(i);
        match &entry.protocol {
            Some(protocol) => {
                let fit = protocol.size();
                let rect = Rect {
                    x: area.x + area.width.saturating_sub(fit.width) / 2,
                    y: area.y,
                    width: fit.width.min(area.width),
                    height: fit.height.min(area.height),
                };
                Image::new(protocol).render(rect, buf);
                entry.id = entry
                    .id
                    .or_else(|| sent_id(buf.cell((rect.x, rect.y))?.symbol()));
                self.shown = Some((key.into(), rect));
            }
            None => art.draw(buf, area),
        }
        self.entries.push(entry);
    }

    /// The encoding asked by the last frame, if any.
    pub(crate) fn job(&mut self) -> Option<Job> {
        let job = self.job.take()?;
        self.entries.push(Entry {
            key: job.key.clone(),
            size: job.size,
            protocol: None,
            id: None,
        });
        if self.entries.len() > KEPT {
            forget(&[self.entries.remove(0)]);
        }
        Some(job)
    }

    /// Stores a finished encoding.
    pub(crate) fn done(&mut self, key: &str, size: Size, protocol: Option<Protocol>) {
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| e.key == key && e.size == size)
        {
            e.protocol = protocol;
        }
    }

    /// Frees every image in the terminal.
    pub(crate) fn clear(&mut self) {
        forget(&self.entries);
        self.entries.clear();
    }
}

/// The image id in a Kitty transmission.
fn sent_id(symbol: &str) -> Option<u32> {
    let rest = symbol.split_once("_Gq=2,i=")?.1;
    rest.split(',').next()?.parse().ok()
}

fn forget(entries: &[Entry]) {
    let mut out = std::io::stdout();
    for id in entries.iter().filter_map(|e| e.id) {
        let _ = write!(out, "\x1b_Gq=2,a=d,d=I,i={id}\x1b\\");
    }
    let _ = out.flush();
}
