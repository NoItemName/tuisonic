//! Music library models. Fields a server may omit are `Option`.

use std::collections::HashSet;
use std::fmt;
use std::time::Duration;

use crate::{Mark, ReplayGain, groups, sort_folders};

macro_rules! id {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub String);

        impl $name {
            /// The raw server id. Opaque: never parse it or use it as a file name.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}

id! {
    /// Song id.
    SongId,
    /// Album id.
    AlbumId,
    /// Artist id.
    ArtistId,
    /// Playlist id.
    PlaylistId,
    /// Cover art id.
    CoverId,
    /// Music folder id: one of the server's library roots.
    MusicFolderId,
    /// Directory id, used when browsing by folders.
    FolderId,
}

/// How the library is browsed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Browse {
    /// By the files' tags: artists and albums.
    #[default]
    Tags,
    /// By the directories on the server.
    Folders,
}

impl Browse {
    /// The mode named `tags` or `folders`.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "tags" => Some(Self::Tags),
            "folders" => Some(Self::Folders),
            _ => None,
        }
    }

    /// The name written in the configuration and the preferences.
    pub fn name(self) -> &'static str {
        match self {
            Self::Tags => "tags",
            Self::Folders => "folders",
        }
    }

    /// The other mode.
    pub fn toggled(self) -> Self {
        match self {
            Self::Tags => Self::Folders,
            Self::Folders => Self::Tags,
        }
    }
}

/// A library root of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MusicFolder {
    /// Server id.
    pub id: MusicFolderId,
    /// Display name.
    pub name: String,
}

/// A directory without its contents. Albums are directories too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// Server id.
    pub id: FolderId,
    /// Display name.
    pub name: String,
    /// Artist name.
    pub artist: Option<String>,
    /// Cover art id.
    pub cover: Option<CoverId>,
    /// Favorite and rating.
    pub mark: Mark,
}

/// What a directory holds, in server order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Directory {
    /// Subdirectories.
    pub folders: Vec<Folder>,
    /// Songs directly inside.
    pub songs: Vec<Song>,
    /// Runs of folders that share a primary artist, each shown as one row; set
    /// by [`Directory::grouped`].
    pub groups: Vec<Group>,
}

/// Folders of one primary artist, shown as one row. The folders stay in
/// [`Directory::folders`]; the group only points at them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Index, among the folders, of the first folder of the group.
    pub first: usize,
    /// Number of folders in the group, at least two.
    pub len: usize,
    /// The primary artist, spelled as the first folder spells it.
    pub artist: String,
}

impl Directory {
    /// The folders sorted by primary artist, with a group for each artist that
    /// has two or more of them.
    pub fn grouped(mut self) -> Self {
        sort_folders(&mut self.folders);
        self.groups = groups(&self.folders);
        self
    }

    /// Several directories as one, by name whatever the case, without what
    /// `left_out` holds. An id is listed once; equal names are not enough.
    pub fn merged(found: Vec<Self>, left_out: &[Self]) -> Self {
        let mut folders: HashSet<_> = left_out
            .iter()
            .flat_map(|d| d.folders.iter().map(|f| f.id.clone()))
            .collect();
        let mut songs: HashSet<_> = left_out
            .iter()
            .flat_map(|d| d.songs.iter().map(|s| s.id.clone()))
            .collect();
        let mut all = Self::default();
        for directory in found {
            let new = directory.folders.into_iter();
            all.folders
                .extend(new.filter(|f| folders.insert(f.id.clone())));
            let new = directory.songs.into_iter();
            all.songs.extend(new.filter(|s| songs.insert(s.id.clone())));
        }
        all.folders.sort_by_cached_key(|f| f.name.to_lowercase());
        all.songs.sort_by_cached_key(|s| s.title.to_lowercase());
        all
    }

    /// The contents of folders that make up one: folders by name, songs kept
    /// in the order of the folder they came from, each id once. Songs are not
    /// re-sorted, so one folder's songs never mix with another's.
    pub fn joined(found: Vec<Self>) -> Self {
        let mut folders = HashSet::new();
        let mut songs = HashSet::new();
        let mut all = Self::default();
        for directory in found {
            all.folders.extend(
                directory
                    .folders
                    .into_iter()
                    .filter(|f| folders.insert(f.id.clone())),
            );
            all.songs.extend(
                directory
                    .songs
                    .into_iter()
                    .filter(|s| songs.insert(s.id.clone())),
            );
        }
        all.folders.sort_by_cached_key(|f| f.name.to_lowercase());
        all
    }
}

/// An artist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artist {
    /// Server id.
    pub id: ArtistId,
    /// Display name.
    pub name: String,
    /// Number of albums, when known.
    pub album_count: Option<u32>,
    /// Favorite and rating.
    pub mark: Mark,
}

/// An album without its songs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    /// Server id.
    pub id: AlbumId,
    /// Display name.
    pub name: String,
    /// Artist name.
    pub artist: Option<String>,
    /// Artist id.
    pub artist_id: Option<ArtistId>,
    /// Cover art id.
    pub cover: Option<CoverId>,
    /// Number of songs.
    pub song_count: Option<u32>,
    /// Total duration.
    pub duration: Option<Duration>,
    /// Release year.
    pub year: Option<u32>,
    /// Genre.
    pub genre: Option<String>,
    /// Favorite and rating.
    pub mark: Mark,
}

/// A song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    /// Server id.
    pub id: SongId,
    /// Title.
    pub title: String,
    /// Artist name.
    pub artist: Option<String>,
    /// Album name.
    pub album: Option<String>,
    /// Album id.
    pub album_id: Option<AlbumId>,
    /// Cover art id.
    pub cover: Option<CoverId>,
    /// Track number.
    pub track: Option<u32>,
    /// Disc number.
    pub disc: Option<u32>,
    /// Release year.
    pub year: Option<u32>,
    /// Duration.
    pub duration: Option<Duration>,
    /// File extension without the dot, such as `flac`.
    pub suffix: Option<String>,
    /// Bit rate in kbps.
    pub bit_rate: Option<u32>,
    /// Loudness figures; empty when the server sends none.
    pub replay_gain: ReplayGain,
    /// Artist id.
    pub artist_id: Option<ArtistId>,
    /// Favorite and rating.
    pub mark: Mark,
}

/// A playlist without its songs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    /// Server id.
    pub id: PlaylistId,
    /// Display name.
    pub name: String,
    /// Number of songs.
    pub song_count: Option<u32>,
    /// It belongs to somebody else, or the server says it cannot be changed.
    pub read_only: bool,
}

/// Album ordering for listings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlbumOrder {
    /// Most recently added first.
    Newest,
    /// Random selection.
    Random,
    /// Alphabetical by album name.
    ByName,
}

/// Search results.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    /// Matching artists.
    pub artists: Vec<Artist>,
    /// Matching albums.
    pub albums: Vec<Album>,
    /// Matching songs.
    pub songs: Vec<Song>,
}

/// One line of lyrics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricLine {
    /// When it is sung; `None` in lyrics without timing.
    pub at: Option<std::time::Duration>,
    /// What is sung.
    pub text: String,
}

/// The words of a song.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lyrics {
    /// Every line says when it is sung, and they are in that order.
    pub synced: bool,
    /// The lines.
    pub lines: Vec<LyricLine>,
}

impl Lyrics {
    /// The line being sung at `position`; `None` without timing or before the
    /// first one.
    pub fn line_at(&self, position: std::time::Duration) -> Option<usize> {
        if !self.synced {
            return None;
        }
        self.lines
            .partition_point(|l| l.at.is_some_and(|at| at <= position))
            .checked_sub(1)
    }
}
