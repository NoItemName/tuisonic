//! Changes to playlists, and what became of them.

use crate::{Playlist, PlaylistId, Song, SongId, SourceError};

/// A change to an existing playlist. It carries what the user was looking at:
/// if the server holds something else by now, nothing is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaylistEdit {
    /// Put these at the end.
    Add(Vec<SongId>),
    /// Take out one entry, by position: a song may be listed twice.
    Remove {
        /// The entries on screen.
        seen: Vec<SongId>,
        /// The one to take out.
        index: usize,
    },
    /// Put the entry at `from` in the position `to`.
    Move {
        /// The entries on screen.
        seen: Vec<SongId>,
        /// Where it is.
        from: usize,
        /// Where it goes.
        to: usize,
    },
    /// Give it another name.
    Rename {
        /// The name on screen.
        seen: String,
        /// The new one.
        name: String,
    },
    /// Delete it.
    Delete {
        /// The name the user confirmed.
        seen_name: String,
        /// How many songs it had then, when known.
        seen_count: Option<u32>,
        /// The entries on screen, if it was open.
        seen: Option<Vec<SongId>>,
    },
}

/// One write to the playlists of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaylistJob {
    /// A new playlist with these songs.
    Create {
        /// Its name.
        name: String,
        /// Its songs, in order.
        songs: Vec<SongId>,
    },
    /// A change to one that exists.
    Edit {
        /// Which one.
        id: PlaylistId,
        /// Its name, for messages.
        name: String,
        /// What to do.
        edit: PlaylistEdit,
    },
}

/// How a write ended. Only [`PlaylistResult::Done`] is a success, and it is
/// only said after reading the server again.
#[derive(Clone, Debug)]
pub enum PlaylistResult {
    /// The server holds what was asked for.
    Done,
    /// It no longer holds what the user saw. Nothing was written.
    Changed,
    /// It belongs to somebody else. Nothing was written.
    ReadOnly,
    /// It has songs the server does not show, which a change would drop.
    /// Nothing was written.
    HiddenSongs,
    /// The request does not fit in what this server accepts. Nothing was
    /// written.
    TooLong,
    /// The playlist is as it was; the error is the server's, if it gave one.
    NotApplied(Option<SourceError>),
    /// It changed, but not into what was asked for.
    Mismatch,
    /// Something was sent and could not be checked.
    Unconfirmed(SourceError),
}

/// What the server was last read to hold.
#[derive(Clone, Debug)]
pub enum PlaylistNow {
    /// It could not be read.
    Unknown,
    /// There is no such playlist.
    Gone,
    /// The playlist and its songs.
    Holds {
        /// Its data.
        playlist: Playlist,
        /// Every entry, in order.
        songs: Vec<Song>,
    },
}

/// The answer to a [`PlaylistJob`].
#[derive(Clone, Debug)]
pub struct PlaylistReport {
    /// How it ended.
    pub result: PlaylistResult,
    /// What the server holds now.
    pub now: PlaylistNow,
}
