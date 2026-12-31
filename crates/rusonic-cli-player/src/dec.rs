//! Symphonia wrapper producing interleaved f32 with sample-accurate seek.
use std::io::{Read, Seek, SeekFrom};

use rusonic_cli_domain::{Format, ReplayGain};
use symphonia::core::codecs::audio::well_known::{CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_VORBIS};
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::{Error, Result};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{MetadataOptions, RawValue, StandardTag, Tag};
use symphonia::core::units::{Time, TimeBase};

/// Our own reasons for refusing a stream, told apart from Symphonia's.
pub(crate) const NO_AUDIO_TRACK: &str = "no audio track";
pub(crate) const NO_AUDIO_PARAMETERS: &str = "no audio parameters";

/// An open, decodable audio stream.
pub(crate) struct Dec {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    tb: Option<TimeBase>,
    /// Drop everything before this frame (track timeline, encoder delay excluded).
    skip_to: i64,
    /// Encoder delay not handled by the demuxer/decoder, and first frame past the end.
    lead: i64,
    end: Option<i64>,
    trim_end: bool,
    num_frames: Option<u64>,
    /// Sample rate of the decoded audio.
    pub(crate) rate: u32,
    /// Channel count of the decoded audio.
    pub(crate) channels: usize,
    /// Whether this is MP3, whose accurate seek reads everything up to the target.
    pub(crate) mp3: bool,
    /// Whether the source could seek when it was opened.
    pub(crate) seekable: bool,
    codec_id: AudioCodecId,
}

impl Dec {
    /// Probes the source and builds the decoder.
    pub(crate) fn open(
        mut src: Box<dyn MediaSource>,
        mime: &str,
        ext: Option<&str>,
    ) -> Result<Self> {
        let is_mp4 =
            matches!(mime, "audio/mp4" | "audio/x-m4a" | "video/mp4") || ext == Some("m4a");
        let edit = if is_mp4 && src.is_seekable() {
            mp4_edit(&mut src)?
        } else {
            None
        };
        let mut hint = Hint::new();
        if !mime.is_empty() {
            hint.mime_type(mime);
        }
        if let Some(e) = ext {
            hint.with_extension(e);
        }
        let seekable = src.is_seekable();
        let mss = MediaSourceStream::new(src, Default::default());
        let format = symphonia::default::get_probe().probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )?;
        let t = format
            .default_track(TrackType::Audio)
            .ok_or(Error::Unsupported(NO_AUDIO_TRACK))?;
        let mut params = t
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or(Error::Unsupported(NO_AUDIO_PARAMETERS))?
            .clone();
        let (mut lead, mut end) = (0, None);
        if params.codec == CODEC_ID_OPUS {
            // Hide the pre-skip from the decoder and trim here.
            lead = t.delay.unwrap_or(0) as i64;
            end = t.num_frames.map(|n| n as i64 - lead);
            if let Some(x) = params.extra_data.as_mut().filter(|x| x.len() >= 12) {
                x[10..12].fill(0);
            }
        }
        if let Some((start, len_secs)) = edit {
            lead = start;
            // Fragmented files write a zero length, meaning "to the end".
            end = (len_secs > 0.0)
                .then(|| (len_secs * params.sample_rate.unwrap_or(0) as f64).round() as i64);
        }
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        registry.register_audio_decoder::<symphonia_opus::OpusDecoder>();
        let decoder = registry.make_audio_decoder(&params, &AudioDecoderOptions::default())?;
        Ok(Self {
            track: t.id,
            tb: t.time_base,
            skip_to: 0,
            lead,
            end,
            trim_end: params.codec == CODEC_ID_OPUS,
            num_frames: t.num_frames,
            rate: params.sample_rate.unwrap_or(0),
            channels: params.channels.as_ref().map_or(0, |c| c.count()),
            mp3: params.codec == CODEC_ID_MP3,
            seekable,
            codec_id: params.codec,
            decoder,
            format,
        })
    }

    /// Length in seconds, when the container knows it.
    pub(crate) fn duration_secs(&self) -> Option<f64> {
        let frames = self.end.or(self.num_frames.map(|n| n as i64))?;
        (self.rate > 0 && frames > 0).then(|| frames as f64 / self.rate as f64)
    }

    /// Replaces `out` with the next decoded packet. Returns false at the end of the track.
    pub(crate) fn next(&mut self, out: &mut Vec<f32>, tmp: &mut Vec<f32>) -> Result<bool> {
        out.clear();
        loop {
            let pkt = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(e) => return Err(e),
            };
            if pkt.track_id != self.track {
                continue;
            }
            let buf = match self.decoder.decode(&pkt) {
                Ok(b) => b,
                Err(Error::DecodeError(_)) => continue,
                Err(e) => return Err(e),
            };
            if buf.frames() == 0 {
                continue;
            }
            self.rate = buf.spec().rate();
            self.channels = buf.spec().channels().count();
            buf.copy_to_vec_interleaved(tmp);
            // Position of the first decoded frame on the track timeline.
            let ticks = pkt.pts.saturating_add(pkt.trim_start).get() as f64;
            let secs = self
                .tb
                .map_or(0.0, |tb| tb.numer.get() as f64 / tb.denom.get() as f64);
            let pos = (ticks * secs * self.rate as f64).round() as i64 - self.lead;
            let mut frames = buf.frames() as i64;
            if self.trim_end {
                frames -= pkt.trim_end.get() as i64;
            }
            if self.tb.is_none() {
                out.extend_from_slice(tmp);
                return Ok(true);
            }
            let from = (self.skip_to - pos).clamp(0, frames.max(0));
            let to = self
                .end
                .map_or(frames, |e| (e - pos).clamp(0, frames.max(0)));
            // A packet skipped whole still returns, so a long skip stays
            // responsive to seeks.
            if from >= to {
                return Ok(true);
            }
            out.extend_from_slice(&tmp[from as usize * self.channels..to as usize * self.channels]);
            return Ok(true);
        }
    }

    /// Drops what comes before `secs`, decoding up to it. Needs no seeking.
    pub(crate) fn skip_to(&mut self, secs: f64) {
        self.skip_to = (secs * self.rate as f64).round() as i64;
    }

    /// The transcoding format the audio is in, if it is one of them.
    pub(crate) fn format(&self) -> Option<Format> {
        match self.codec_id {
            CODEC_ID_OPUS => Some(Format::Opus),
            CODEC_ID_MP3 => Some(Format::Mp3),
            CODEC_ID_VORBIS => Some(Format::Ogg),
            _ => None,
        }
    }

    /// The ReplayGain figures in the tags read so far.
    pub(crate) fn replay_gain(&mut self) -> ReplayGain {
        let mut found = ReplayGain::default();
        let mut log = self.format.metadata();
        loop {
            if let Some(revision) = log.current() {
                let per_track = revision.per_track.iter().flat_map(|t| &t.metadata.tags);
                for tag in revision.media.tags.iter().chain(per_track) {
                    read_gain(&mut found, tag);
                }
            }
            if log.pop().is_none() {
                return found;
            }
        }
    }

    /// Lands exactly on `secs`: decodes a short preroll so the codec state has converged.
    pub(crate) fn seek(&mut self, secs: f64, mode: SeekMode) -> Result<()> {
        const PREROLL: f64 = 0.1;
        let start = (secs - PREROLL).max(0.0) + self.lead as f64 / self.rate.max(1) as f64;
        let time = Time::try_from_secs_f64(start).ok_or(Error::Unsupported("bad time"))?;
        self.format.seek(
            mode,
            SeekTo::Time {
                time,
                track_id: Some(self.track),
            },
        )?;
        self.decoder.reset();
        self.skip_to = (secs * self.rate as f64).round() as i64;
        Ok(())
    }
}

/// Keeps the figure a tag states, if it is one of ReplayGain's.
fn read_gain(found: &mut ReplayGain, tag: &Tag) {
    // "-6.50 dB", "0.987654".
    let number = |text: &str| {
        let first = text.split_whitespace().next()?;
        let end = first.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        end.parse::<f32>().ok().filter(|n| n.is_finite())
    };
    // Opus states gains in 1/256 dB, 5 dB under ReplayGain's reference.
    let r128 = |value: &RawValue| number(&value.to_string()).map(|n| n / 256.0 + 5.0);
    match &tag.std {
        Some(StandardTag::ReplayGainTrackGain(v)) => found.track_gain = number(v),
        Some(StandardTag::ReplayGainTrackPeak(v)) => found.track_peak = number(v),
        Some(StandardTag::ReplayGainAlbumGain(v)) => found.album_gain = number(v),
        Some(StandardTag::ReplayGainAlbumPeak(v)) => found.album_peak = number(v),
        _ if tag.raw.key.eq_ignore_ascii_case("R128_TRACK_GAIN") => {
            found.track_gain = found.track_gain.or_else(|| r128(&tag.raw.value));
        }
        _ if tag.raw.key.eq_ignore_ascii_case("R128_ALBUM_GAIN") => {
            found.album_gain = found.album_gain.or_else(|| r128(&tag.raw.value));
        }
        _ => {}
    }
}

/// Reads the MP4 edit list: (first valid media frame, valid length in seconds).
/// Symphonia 0.6.1 parses `elst` but does not apply it, so AAC gapless needs this.
fn mp4_edit(src: &mut Box<dyn MediaSource>) -> std::io::Result<Option<(i64, f64)>> {
    let be = |b: &[u8]| b.iter().fold(0u64, |a, x| a << 8 | *x as u64);
    let len = src.byte_len().unwrap_or(0);
    let (mut at, mut found) = (0u64, None);
    while at.saturating_add(8) <= len {
        src.seek(SeekFrom::Start(at))?;
        let mut h = [0u8; 16];
        src.read_exact(&mut h[..8])?;
        let mut size = be(&h[..4]);
        if size == 1 {
            src.read_exact(&mut h[8..])?;
            size = be(&h[8..]);
        }
        if &h[4..8] == b"moov" && (8..32 << 20).contains(&size) {
            let mut m = vec![0; size as usize - 8];
            src.read_exact(&mut m)?;
            let find = |tag: &[u8]| m.windows(4).position(|w| w == tag).map(|p| &m[p + 4..]);
            if let (Some(v), Some(e)) = (find(b"mvhd"), find(b"elst"))
                && v.len() >= 24
                && e.len() >= 24
            {
                let scale = if v[0] == 1 {
                    be(&v[20..24])
                } else {
                    be(&v[12..16])
                };
                // Only the common case: a single edit.
                if be(&e[4..8]) == 1 && scale > 0 {
                    let (dur, start) = if e[0] == 1 {
                        (be(&e[8..16]), be(&e[16..24]))
                    } else {
                        (be(&e[8..12]), be(&e[12..16]))
                    };
                    found = Some((start as i64, dur as f64 / scale as f64));
                }
            }
            break;
        }
        if size < 8 {
            break;
        }
        at = at.saturating_add(size);
    }
    src.seek(SeekFrom::Start(0))?;
    Ok(found)
}
