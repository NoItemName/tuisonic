//! How songs are asked for and how loud they are played.

/// A format the server can be asked to transcode to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Opus, preferred: it joins tracks without gaps.
    Opus,
    /// MP3.
    Mp3,
    /// Ogg Vorbis.
    Ogg,
}

impl Format {
    /// The format named `opus`, `mp3` or `ogg`.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "opus" => Some(Self::Opus),
            "mp3" => Some(Self::Mp3),
            "ogg" => Some(Self::Ogg),
            _ => None,
        }
    }

    /// The name sent to the server, also the file extension.
    pub fn name(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
        }
    }

    /// Whether a file with this extension is already in the format.
    pub fn is_suffix(self, suffix: &str) -> bool {
        suffix.eq_ignore_ascii_case(self.name())
    }
}

/// Which ReplayGain figure levels the songs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GainMode {
    /// Songs play as they are.
    #[default]
    Off,
    /// Every song at the same loudness.
    Track,
    /// Every album at the same loudness, keeping its own contrasts.
    Album,
}

impl GainMode {
    /// The mode named `off`, `track` or `album`.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "off" => Some(Self::Off),
            "track" => Some(Self::Track),
            "album" => Some(Self::Album),
            _ => None,
        }
    }

    /// The name written in the configuration and the preferences.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Track => "track",
            Self::Album => "album",
        }
    }

    /// The next mode, in a cycle.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Track,
            Self::Track => Self::Album,
            Self::Album => Self::Off,
        }
    }
}

/// ReplayGain figures of a song, as the server or the file states them. Gains
/// are in dB; peaks are sample amplitudes, 1.0 being full scale. All finite.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReplayGain {
    /// Gain that levels this song.
    pub track_gain: Option<f32>,
    /// Loudest sample of the song.
    pub track_peak: Option<f32>,
    /// Gain that levels its album.
    pub album_gain: Option<f32>,
    /// Loudest sample of the album.
    pub album_peak: Option<f32>,
    /// What the server suggests when it has no gain.
    pub fallback_gain: Option<f32>,
}

// No field is ever NaN.
impl Eq for ReplayGain {}

impl ReplayGain {
    /// The gain and peak `mode` asks for, or those of the other kind.
    fn pick(&self, mode: GainMode) -> Option<(f32, Option<f32>)> {
        let track = self.track_gain.map(|g| (g, self.track_peak));
        let album = self.album_gain.map(|g| (g, self.album_peak));
        match mode {
            GainMode::Off => None,
            GainMode::Track => track.or(album),
            GainMode::Album => album.or(track),
        }
    }

    /// What to multiply the samples by. `server` wins over the `file`'s tags.
    /// The peak keeps the result from clipping; without one nothing is raised.
    pub fn factor(mode: GainMode, server: &Self, file: &Self) -> f32 {
        if mode == GainMode::Off {
            return 1.0;
        }
        let found = server.pick(mode).or_else(|| file.pick(mode));
        let Some((db, peak)) = found.or_else(|| server.fallback_gain.map(|g| (g, None))) else {
            return 1.0;
        };
        let factor = 10f32.powf(db / 20.0);
        let ceiling = peak.filter(|p| *p > 0.0).map_or(1.0, |p| 1.0 / p);
        factor.min(ceiling)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gains(track: f32, peak: Option<f32>, album: f32) -> ReplayGain {
        ReplayGain {
            track_gain: Some(track),
            track_peak: peak,
            album_gain: Some(album),
            album_peak: peak,
            fallback_gain: None,
        }
    }

    #[test]
    fn names_round_trip() {
        for format in [Format::Opus, Format::Mp3, Format::Ogg] {
            assert_eq!(Format::parse(format.name()), Some(format));
        }
        assert_eq!(Format::parse("flac"), None);
        assert!(Format::Mp3.is_suffix("MP3"));
        let mut mode = GainMode::Off;
        for name in ["off", "track", "album"] {
            assert_eq!((mode.name(), GainMode::parse(name)), (name, Some(mode)));
            mode = mode.next();
        }
        assert_eq!(mode, GainMode::Off);
        assert_eq!(GainMode::parse("on"), None);
    }

    #[test]
    fn the_factor_follows_the_mode_and_never_clips() {
        let none = ReplayGain::default();
        let of = |mode, s: &ReplayGain, f: &ReplayGain| ReplayGain::factor(mode, s, f);
        let half = -6.0206;
        let song = gains(half, Some(0.9), 2.0 * half);
        assert_eq!(of(GainMode::Off, &song, &song), 1.0);
        assert!((of(GainMode::Track, &song, &none) - 0.5).abs() < 1e-4);
        assert!((of(GainMode::Album, &song, &none) - 0.25).abs() < 1e-4);
        // The server first, the file when the server says nothing.
        assert!((of(GainMode::Track, &none, &song) - 0.5).abs() < 1e-4);
        assert!((of(GainMode::Track, &song, &gains(0.0, None, 0.0)) - 0.5).abs() < 1e-4);
        // A boost stops at the peak, and without one there is no boost.
        assert!((of(GainMode::Track, &gains(12.0, Some(0.5), 0.0), &none) - 2.0).abs() < 1e-4);
        assert_eq!(of(GainMode::Track, &gains(12.0, None, 0.0), &none), 1.0);
        assert_eq!(
            of(GainMode::Track, &gains(12.0, Some(0.0), 0.0), &none),
            1.0
        );
        // Only one kind of figure: it serves both modes.
        let only = ReplayGain {
            album_gain: Some(half),
            ..none
        };
        assert!((of(GainMode::Track, &only, &none) - 0.5).abs() < 1e-4);
        let only = ReplayGain {
            track_gain: Some(half),
            ..none
        };
        assert!((of(GainMode::Album, &only, &none) - 0.5).abs() < 1e-4);
        let fallback = ReplayGain {
            fallback_gain: Some(half),
            ..none
        };
        assert!((of(GainMode::Track, &fallback, &none) - 0.5).abs() < 1e-4);
        assert!((of(GainMode::Track, &fallback, &song) - 0.5).abs() < 1e-4);
        assert_eq!(of(GainMode::Album, &none, &none), 1.0);
    }
}
