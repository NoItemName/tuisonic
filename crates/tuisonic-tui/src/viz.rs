//! Visualisers, fed only by the samples the player reports.

use std::sync::Arc;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Color,
    symbols::Marker,
    widgets::{
        Widget,
        canvas::{Canvas, Line},
    },
};
use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex};
use tuisonic_app::Viz;
use tuisonic_art::Audio;
use tuisonic_domain::Player;

const SIZE: usize = 2048;
const BANDS: usize = 96;
const BLOCKS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const QUIET: f32 = 0.005;

/// FFT state and smoothed band levels. Buffers are reused between frames.
pub(crate) struct Analyser {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    samples: Vec<f32>,
    input: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    levels: [f32; BANDS],
    peaks: [f32; BANDS],
    /// Slowly adapting maxima of level, bass and treble.
    maxima: [f32; 3],
    /// Recent average of the bass.
    average: f32,
    since_beat: f32,
    audio: Audio,
}

/// Smallest maxima, so that near silence is not blown up.
const FLOORS: [f32; 3] = [0.05, 10.0, 3.0];

impl Analyser {
    /// What the music is doing, from the last update.
    pub(crate) fn audio(&self) -> Audio {
        self.audio
    }

    fn listen(&mut self, rate: f32, dt: f32) {
        let squares: f32 = self.samples.iter().map(|s| s * s).sum();
        let hz = rate / SIZE as f32;
        let last = self.spectrum.len();
        let energy = |from: f32, to: f32| {
            let from = ((from / hz) as usize).clamp(1, last);
            // At high sample rates the whole bass fits in less than a bin.
            let to = ((to / hz) as usize)
                .clamp(1, last)
                .max((from + 1).min(last));
            self.spectrum[from..to]
                .iter()
                .map(|c| c.norm_sqr())
                .sum::<f32>()
                .sqrt()
        };
        let raw = [
            (squares / SIZE as f32).sqrt(),
            energy(0.0, 150.0),
            energy(4000.0, rate),
        ];
        let mut out = [0.0; 3];
        for i in 0..3 {
            self.maxima[i] = (self.maxima[i] * (1.0 - dt * 0.1))
                .max(raw[i])
                .max(FLOORS[i]);
            out[i] = (raw[i] / self.maxima[i]).clamp(0.0, 1.0);
        }
        self.since_beat += dt;
        let beat = raw[1] > FLOORS[1] && raw[1] > self.average * 1.35 && self.since_beat >= 0.25;
        if beat {
            self.since_beat = 0.0;
        }
        self.average += (raw[1] - self.average) * (dt / 0.8).min(1.0);
        self.audio = Audio {
            level: out[0],
            bass: out[1],
            treble: out[2],
            beat,
        };
    }

    /// Plans the transform and allocates the buffers.
    pub(crate) fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(SIZE);
        let window = (0..SIZE)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SIZE as f32).cos())
            .collect();
        Self {
            window,
            samples: vec![0.0; SIZE],
            input: fft.make_input_vec(),
            spectrum: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            levels: [0.0; BANDS],
            peaks: [0.0; BANDS],
            maxima: FLOORS,
            average: 0.0,
            since_beat: 0.0,
            audio: Audio::default(),
            fft,
        }
    }

    /// Whether bars are still visible and need more frames.
    pub(crate) fn active(&self) -> bool {
        self.peaks.iter().any(|p| *p > QUIET)
    }

    /// Reads the latest samples and advances the animation by `dt` seconds.
    pub(crate) fn update(&mut self, player: &dyn Player, rate: u32, dt: f32) {
        player.samples(&mut self.samples);
        for ((out, s), w) in self.input.iter_mut().zip(&self.samples).zip(&self.window) {
            *out = s * w;
        }
        if self
            .fft
            .process_with_scratch(&mut self.input, &mut self.spectrum, &mut self.scratch)
            .is_err()
        {
            return;
        }
        let rate = if rate == 0 { 44_100 } else { rate } as f32;
        self.listen(rate, dt);
        let top = 16_000.0_f32.min(rate / 2.0);
        let bin =
            |band: usize| 40.0 * (top / 40.0).powf(band as f32 / BANDS as f32) / rate * SIZE as f32;
        let last = self.spectrum.len() - 1;
        for i in 0..BANDS {
            let (from, to) = (bin(i), bin(i + 1));
            let magnitude = if to - from < 1.0 {
                // Narrower than one bin: interpolate so low bands differ.
                let mid = (from + to) / 2.0;
                let k = (mid as usize).min(last - 1);
                let f = mid - k as f32;
                self.spectrum[k].norm() * (1.0 - f) + self.spectrum[k + 1].norm() * f
            } else {
                let range = (from as usize).min(last)..(to as usize).min(last);
                self.spectrum[range]
                    .iter()
                    .map(|c| c.norm())
                    .fold(0.0, f32::max)
            };
            let db = 20.0 * (magnitude * 4.0 / SIZE as f32).max(1e-9).log10();
            let target = ((db + 62.0) / 56.0).clamp(0.0, 1.0);
            let level = &mut self.levels[i];
            *level = if target > *level {
                *level + (target - *level) * 0.7
            } else {
                target.max(*level - dt * 1.8)
            };
            self.peaks[i] = (self.peaks[i] - dt * 0.5).max(*level);
        }
    }

    /// Draws the chosen visualiser into `area`; `peak` marks the falling tops.
    pub(crate) fn draw(&self, buf: &mut Buffer, area: Rect, mode: Viz, colour: Color, peak: Color) {
        if area.is_empty() {
            return;
        }
        match mode {
            Viz::Spectrum => self.bars(buf, area, (colour, peak), false),
            Viz::Mirror => self.bars(buf, area, (colour, peak), true),
            Viz::Scope => self.scope(buf, area, colour),
            Viz::Off => {}
        }
    }

    fn bars(&self, buf: &mut Buffer, area: Rect, (colour, top): (Color, Color), mirror: bool) {
        let (width, gap) = if area.width >= 90 { (2, 1) } else { (1, 0) };
        // Columns share the whole width, so some bars are one cell wider.
        let span = usize::from(area.width + gap);
        let count = (span / usize::from(width + gap)).max(1);
        let mirrored = mirror && area.height > 1;
        let height = if mirrored {
            area.height / 2
        } else {
            area.height
        };
        let base = area.y + height;
        let slice = |v: &[f32; BANDS], i: usize| {
            let from = i * BANDS / count;
            let to = ((i + 1) * BANDS / count).clamp(from + 1, BANDS);
            v[from.min(BANDS - 1)..to]
                .iter()
                .copied()
                .fold(0.0, f32::max)
        };
        for i in 0..count {
            let eighths = (slice(&self.levels, i) * f32::from(height * 8)) as u16;
            let peak = (slice(&self.peaks, i) * f32::from(height * 8)) as u16;
            let x = area.x + (i * span / count) as u16;
            let end = area.x + ((i + 1) * span / count) as u16 - gap;
            for row in 0..height {
                let fill = eighths.saturating_sub(row * 8).min(8) as usize;
                for dx in 0..end.saturating_sub(x) {
                    if let Some(cell) = buf.cell_mut((x + dx, base - 1 - row)) {
                        if fill > 0 {
                            cell.set_char(BLOCKS[fill]).set_fg(colour);
                        } else if !mirrored && peak >= 8 && peak / 8 == row {
                            cell.set_char('▁').set_fg(top);
                        }
                    }
                    if mirrored
                        && fill > 0
                        && let Some(cell) = buf.cell_mut((x + dx, base + row))
                    {
                        // A top-aligned partial block is the inverse of a bottom one.
                        if fill == 8 {
                            cell.set_char('█').set_fg(colour);
                        } else {
                            let background = cell.bg;
                            cell.set_char(BLOCKS[8 - fill])
                                .set_fg(background)
                                .set_bg(colour);
                        }
                    }
                }
            }
        }
    }

    fn scope(&self, buf: &mut Buffer, area: Rect, colour: Color) {
        let shown = SIZE / 2;
        // Start on a rising zero crossing so the wave holds still.
        let start = (1..SIZE - shown)
            .find(|i| self.samples[i - 1] <= 0.0 && self.samples[*i] > 0.0)
            .unwrap_or(0);
        let wave = &self.samples[start..start + shown];
        let points = usize::from(area.width) * 2;
        let at = |i: usize| f64::from(wave[i * (shown - 1) / points.max(1)].clamp(-1.0, 1.0));
        // The canvas paints one background; each cell keeps its own instead.
        let area = area.intersection(buf.area);
        let own: Vec<Color> = area.positions().map(|at| buf[at].bg).collect();
        Canvas::default()
            .marker(Marker::Braille)
            .x_bounds([0.0, points as f64])
            .y_bounds([-1.0, 1.0])
            .paint(|ctx| {
                for i in 1..points {
                    ctx.draw(&Line::new(
                        (i - 1) as f64,
                        at(i - 1),
                        i as f64,
                        at(i),
                        colour,
                    ));
                }
            })
            .render(area, buf);
        for (at, bg) in area.positions().zip(own) {
            buf[at].bg = bg;
        }
    }
}

#[cfg(test)]
mod tests;
