//! What a server said about itself, and the state of its library scan.

use std::collections::BTreeMap;

/// What is known about the server since connecting. The program asks it for
/// capabilities, never for the server's name. A capability only says it is
/// worth trying: a missing endpoint is still found out at first use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerProfile {
    /// Subsonic API version the server answered with.
    pub api_version: Option<String>,
    /// Product, as the server names it. Only for showing and diagnostics.
    pub server_type: Option<String>,
    /// Version of that product.
    pub server_version: Option<String>,
    /// The server declares itself OpenSubsonic.
    pub open_subsonic: bool,
    /// OpenSubsonic extensions and the versions of each one.
    pub extensions: BTreeMap<String, Vec<u32>>,
}

impl ServerProfile {
    /// Whether the server declared this OpenSubsonic extension.
    pub fn has_extension(&self, name: &str) -> bool {
        self.extensions.contains_key(name)
    }

    /// The `stream` parameter that starts a transcoded song at a time, if the
    /// server has one.
    pub fn transcode_offset_param(&self) -> Option<&'static str> {
        if self.has_extension("transcodeOffset") {
            return Some("timeOffset");
        }
        // Its own parameter: it ignores `timeOffset` and declares nothing.
        (self.server_type.as_deref() == Some("airsonic-rs")).then_some("offsetSeconds")
    }

    /// Whether `getLyricsBySongId` is there; otherwise `getLyrics`.
    pub fn synced_lyrics(&self) -> bool {
        self.has_extension("songLyrics")
    }

    /// Whether `star` and `unstar` are worth offering.
    pub fn favorites(&self) -> bool {
        self.speaks(8)
    }

    /// Whether `scrobble` is worth calling.
    pub fn scrobble(&self) -> bool {
        self.speaks(5)
    }

    /// Whether `scrobble` with `submission=false` only announces what is
    /// playing.
    pub fn now_playing(&self) -> bool {
        // Airsonic, which is not OpenSubsonic, and airsonic-rs count it as a play.
        self.open_subsonic && self.server_type.as_deref() != Some("airsonic-rs")
    }

    /// Whether the queue can be saved on the server.
    pub fn play_queue(&self) -> bool {
        self.speaks(12)
    }

    /// The longest address worth sending. Anything past it is sent as a form
    /// or not at all.
    pub fn max_url(&self) -> usize {
        // airsonic-rs takes nothing but GET, and its HTTP library reads
        // addresses up to 64 KiB; elsewhere the usual 8 KiB of a server or proxy.
        match self.server_type.as_deref() {
            Some("airsonic-rs" | "rusonic") => 60_000,
            _ => 8_000,
        }
    }

    /// Whether the API is at least 1.`minor`. A server that says nothing
    /// usable is given the benefit of the doubt.
    fn speaks(&self, minor: u32) -> bool {
        let number = |part: &str| part.parse::<u32>().ok();
        let version = self.api_version.as_deref().and_then(|v| {
            let mut parts = v.split('.');
            Some((number(parts.next()?)?, number(parts.next()?)?))
        });
        version.is_none_or(|found| found >= (1, minor))
    }
}

/// Progress of the server's library scan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanStatus {
    /// A scan is running.
    pub scanning: bool,
    /// Items scanned so far.
    pub count: u64,
}

#[cfg(test)]
mod tests;
