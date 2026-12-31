//! The seek bar: the waveform of the track, or a thin line without one.

use rusonic_cli_domain::Waveform;
use ratatui::{buffer::Buffer, layout::Rect, style::Color};

const BLOCKS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// Draws the bar into `area`, with `ratio` of the track already played.
pub(crate) fn draw(
    buf: &mut Buffer,
    area: Rect,
    wave: Option<&Waveform>,
    ratio: f64,
    played: Color,
    rest: Color,
) {
    if area.is_empty() {
        return;
    }
    let done = (ratio * f64::from(area.width)) as u16;
    let bottom = area.bottom() - 1;
    let wave = wave.filter(|w| !w.peaks.is_empty());
    let count = wave.map_or(0, |w| w.peaks.len());
    for column in 0..area.width {
        let x = area.x + column;
        let colour = if column < done { played } else { rest };
        // Buckets under this column, at least one.
        let from = usize::from(column) * count / usize::from(area.width);
        let to = ((usize::from(column) + 1) * count / usize::from(area.width)).max(from + 1);
        let known = wave.filter(|w| from < w.known.min(count));
        let Some(wave) = known else {
            let thin = if wave.is_none() && column < done {
                '━'
            } else {
                '─'
            };
            if let Some(cell) = buf.cell_mut((x, bottom)) {
                cell.set_char(thin).set_fg(colour);
            }
            continue;
        };
        let peak = wave.peaks[from..to.min(wave.known).min(count)]
            .iter()
            .copied()
            .fold(0.0, f32::max);
        let full = area.height * 8;
        let eighths = ((peak.clamp(0.0, 1.0) * f32::from(full)).round() as u16).max(1);
        for row in 0..area.height {
            let fill = usize::from(eighths.saturating_sub(row * 8).min(8));
            if fill > 0
                && let Some(cell) = buf.cell_mut((x, bottom - row))
            {
                cell.set_char(BLOCKS[fill]).set_fg(colour);
            }
        }
    }
}

#[cfg(test)]
mod tests;
