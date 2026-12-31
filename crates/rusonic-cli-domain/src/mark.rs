//! Favorites and ratings: what the user said about an item.

use crate::{AlbumId, ArtistId, Folder, FolderId, SearchResults, SongId};

/// Highest rating.
pub const MAX_RATING: u8 = 5;

/// What the user set on a song, album, artist or folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    /// Kept as a favorite.
    pub starred: bool,
    /// From 1 to [`MAX_RATING`]; `None` when not rated.
    pub rating: Option<u8>,
}

impl Mark {
    /// The mark after `change`.
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Star(on) => self.starred = on,
            Change::Rate(stars) => self.rating = (stars > 0).then(|| stars.min(MAX_RATING)),
        }
    }
}

/// What can be marked.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// A song.
    Song(SongId),
    /// An album, by its tags.
    Album(AlbumId),
    /// An artist, by its tags.
    Artist(ArtistId),
    /// A directory, which may be an album or an artist.
    Folder(FolderId),
}

impl Target {
    /// Whether it can be rated. The API rates files and directories: an album
    /// or artist id from the tags may name some other file on the server.
    pub fn rateable(&self) -> bool {
        matches!(self, Self::Song(_) | Self::Folder(_))
    }
}

/// One thing to set on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Add to or remove from the favorites.
    Star(bool),
    /// Set the rating; 0 removes it.
    Rate(u8),
}

/// The favorites of the user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Starred {
    /// Directories, from servers that only list favorites by folders.
    pub folders: Vec<Folder>,
    /// Artists, albums and songs.
    pub found: SearchResults,
}
