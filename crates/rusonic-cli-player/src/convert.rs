//! Channel mapping and, when the rates differ, resampling to the device format.
use rusonic_cli_domain::Reason;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};

const CHUNK: usize = 1024;

struct Resample {
    fft: Fft<f32>,
    input: Vec<f32>,
    output: Vec<f32>,
    /// Filter delay still to be discarded, in frames.
    delay: usize,
    frames_in: u64,
    frames_out: u64,
    /// Output sample rate.
    rate: u32,
}

/// Turns decoded audio into the device's rate and channel count.
pub(crate) struct Convert {
    /// Source rate and channel count this was built for.
    pub(crate) source: (u32, usize),
    channels: usize,
    resample: Option<Resample>,
    mapped: Vec<f32>,
}

impl Convert {
    pub(crate) fn new(source: (u32, usize), rate: u32, channels: usize) -> Result<Self, Reason> {
        let resample = if source.0 == rate {
            None
        } else {
            let fft = Fft::<f32>::new(
                source.0 as usize,
                rate as usize,
                CHUNK,
                channels,
                FixedSync::Input,
            )
            .map_err(|e| Reason::CannotResample(e.to_string()))?;
            Some(Resample {
                delay: fft.output_delay(),
                output: vec![0.0; fft.output_frames_max() * channels],
                input: Vec::new(),
                frames_in: 0,
                frames_out: 0,
                rate,
                fft,
            })
        };
        Ok(Self {
            source,
            channels,
            resample,
            mapped: Vec::new(),
        })
    }

    /// Appends the converted form of `pcm` to `out`.
    pub(crate) fn push(&mut self, pcm: &[f32], out: &mut Vec<f32>) -> Result<(), Reason> {
        let (from, to) = (self.source.1.max(1), self.channels);
        self.mapped.clear();
        for f in pcm.chunks_exact(from) {
            match (from, to) {
                (a, b) if a == b => self.mapped.extend_from_slice(f),
                (_, 1) => self.mapped.push(f.iter().sum::<f32>() / from as f32),
                (1, _) => self
                    .mapped
                    .extend((0..to).map(|i| if i < 2 { f[0] } else { 0.0 })),
                _ => self
                    .mapped
                    .extend((0..to).map(|i| f.get(i).copied().unwrap_or(0.0))),
            }
        }
        let Some(r) = &mut self.resample else {
            out.extend_from_slice(&self.mapped);
            return Ok(());
        };
        r.frames_in += (self.mapped.len() / to) as u64;
        r.input.extend_from_slice(&self.mapped);
        while r.input.len() / to >= r.fft.input_frames_next() {
            let used = r.fft.input_frames_next();
            r.process(to, None, u64::MAX, out)?;
            r.input.drain(..used * to);
        }
        Ok(())
    }

    /// Appends the tail held back by the resampler.
    pub(crate) fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), Reason> {
        let to = self.channels;
        let Some(r) = &mut self.resample else {
            return Ok(());
        };
        // In integers: a float ratio can round a whole result up by one frame.
        let (from, rate) = (u64::from(self.source.0), u64::from(r.rate));
        let expected = (r.frames_in * rate).div_ceil(from);
        let mut valid = r.input.len() / to;
        while r.frames_out < expected {
            r.input.resize(r.fft.input_frames_next() * to, 0.0);
            r.process(to, Some(valid), expected, out)?;
            r.input.clear();
            valid = 0;
        }
        Ok(())
    }
}

impl Resample {
    fn process(
        &mut self,
        channels: usize,
        partial: Option<usize>,
        limit: u64,
        out: &mut Vec<f32>,
    ) -> Result<(), Reason> {
        let fail = |e: &dyn std::fmt::Display| Reason::CannotResample(e.to_string());
        let in_frames = self.input.len() / channels;
        let out_frames = self.output.len() / channels;
        let input =
            InterleavedSlice::new(&self.input, channels, in_frames).map_err(|e| fail(&e))?;
        let mut output = InterleavedSlice::new_mut(&mut self.output, channels, out_frames)
            .map_err(|e| fail(&e))?;
        let indexing = partial.map(|n| Indexing::new().partial_len(n));
        let (_, produced) = self
            .fft
            .process_into_buffer(&input, &mut output, indexing.as_ref())
            .map_err(|e| fail(&e))?;
        let skip = self.delay.min(produced);
        self.delay -= skip;
        let take = ((produced - skip) as u64).min(limit.saturating_sub(self.frames_out)) as usize;
        out.extend_from_slice(&self.output[skip * channels..(skip + take) * channels]);
        self.frames_out += take as u64;
        Ok(())
    }
}
