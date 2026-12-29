//! Lenient readers over the response `Value` and conversion into domain models.

use std::collections::HashSet;
use std::time::Duration;

use acli_domain::{
    Album, AlbumId, Artist, ArtistId, CoverId, Directory, Folder, FolderId, MusicFolder,
    MusicFolderId, Playlist, PlaylistId, ReplayGain, SearchResults, Song, SongId,
};
use serde_json::Value;

/// A single child object, whether it came alone or in a list.
pub(crate) fn child<'a>(value: &'a Value, key: &str) -> &'a Value {
    match value.get(key) {
        Some(Value::Array(items)) => items.first().unwrap_or(&Value::Null),
        Some(other) => other,
        None => &Value::Null,
    }
}

/// A list that may be missing or hold a single object.
pub(crate) fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    match value.get(key) {
        Some(Value::Array(items)) => items,
        Some(object @ Value::Object(_)) => std::slice::from_ref(object),
        _ => &[],
    }
}

/// A non-empty string; numbers are accepted as ids.
pub(crate) fn string(value: &Value, key: &str) -> Option<String> {
    match value.get(key) {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

/// A number or numeric string.
pub(crate) fn number(value: &Value, key: &str) -> Option<u64> {
    match value.get(key) {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn small(value: &Value, key: &str) -> Option<u32> {
    number(value, key).and_then(|n| u32::try_from(n).ok())
}

fn positive(value: &Value, key: &str) -> Option<u32> {
    small(value, key).filter(|n| *n > 0)
}

fn duration(value: &Value) -> Option<Duration> {
    number(value, "duration").map(Duration::from_secs)
}

fn artist(v: &Value) -> Option<Artist> {
    Some(Artist {
        id: ArtistId(string(v, "id")?),
        name: string(v, "name").unwrap_or_default(),
        album_count: small(v, "albumCount"),
    })
}

fn album(v: &Value) -> Option<Album> {
    Some(Album {
        id: AlbumId(string(v, "id")?),
        name: string(v, "name")
            .or_else(|| string(v, "title"))
            .or_else(|| string(v, "album"))
            .unwrap_or_default(),
        artist: string(v, "artist"),
        artist_id: string(v, "artistId").map(ArtistId),
        cover: string(v, "coverArt").map(CoverId),
        song_count: small(v, "songCount"),
        duration: duration(v),
        year: positive(v, "year"),
        genre: string(v, "genre"),
    })
}

fn song(v: &Value) -> Option<Song> {
    let id = string(v, "id")?;
    let album_id = string(v, "albumId").map(AlbumId);
    // Servers that send neither (airsonic-rs) serve the cover under the song id.
    let cover = string(v, "coverArt")
        .or_else(|| album_id.is_none().then(|| id.clone()))
        .map(CoverId);
    Some(Song {
        id: SongId(id),
        title: string(v, "title").unwrap_or_default(),
        artist: string(v, "artist"),
        album: string(v, "album"),
        album_id,
        cover,
        track: positive(v, "track"),
        disc: positive(v, "discNumber"),
        year: positive(v, "year"),
        duration: duration(v),
        suffix: string(v, "suffix"),
        bit_rate: small(v, "bitRate"),
        replay_gain: replay_gain(child(v, "replayGain")),
    })
}

/// A finite decimal number or numeric string.
fn decimal(value: &Value, key: &str) -> Option<f32> {
    let found = match value.get(key) {
        Some(Value::Number(n)) => n.as_f64().map(|n| n as f32),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    found.filter(|n| n.is_finite())
}

/// The OpenSubsonic `replayGain` object; all empty when absent.
fn replay_gain(v: &Value) -> ReplayGain {
    ReplayGain {
        track_gain: decimal(v, "trackGain"),
        track_peak: decimal(v, "trackPeak"),
        album_gain: decimal(v, "albumGain"),
        album_peak: decimal(v, "albumPeak"),
        fallback_gain: decimal(v, "fallbackGain"),
    }
}

fn playlist(v: &Value) -> Option<Playlist> {
    Some(Playlist {
        id: PlaylistId(string(v, "id")?),
        name: string(v, "name").unwrap_or_default(),
        song_count: small(v, "songCount"),
    })
}

fn music_folder(v: &Value) -> Option<MusicFolder> {
    Some(MusicFolder {
        id: MusicFolderId(string(v, "id")?),
        name: string(v, "name").unwrap_or_default(),
    })
}

fn folder(v: &Value) -> Option<Folder> {
    Some(Folder {
        id: FolderId(string(v, "id")?),
        name: string(v, "title")
            .or_else(|| string(v, "name"))
            .unwrap_or_default(),
        artist: string(v, "artist"),
        cover: string(v, "coverArt").map(CoverId),
    })
}

/// A flag that is a boolean in JSON and text in XML.
fn flag(value: &Value, key: &str) -> bool {
    match value.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true",
        _ => false,
    }
}

/// Library roots of the `musicFolder` list.
pub(crate) fn music_folders(value: &Value) -> Vec<MusicFolder> {
    list(value, "musicFolder")
        .iter()
        .filter_map(music_folder)
        .collect()
}

/// The top level of a library: directories under `index[]`, loose songs in `child`.
pub(crate) fn folder_index(value: &Value) -> Directory {
    Directory {
        folders: list(value, "index")
            .iter()
            .flat_map(|index| list(index, "artist"))
            .filter_map(folder)
            .collect(),
        songs: songs(value, "child"),
    }
}

/// The `child` list of a directory, split into subdirectories and songs.
pub(crate) fn directory(value: &Value) -> Directory {
    let mut directory = Directory::default();
    for entry in list(value, "child") {
        if flag(entry, "isDir") {
            directory.folders.extend(folder(entry));
        } else {
            directory.songs.extend(song(entry));
        }
    }
    directory
}

/// Artists of the `artist` list under `value`.
pub(crate) fn artists(value: &Value) -> Vec<Artist> {
    list(value, "artist").iter().filter_map(artist).collect()
}

/// Artists grouped under `index[]`.
pub(crate) fn indexed_artists(value: &Value) -> Vec<Artist> {
    list(value, "index").iter().flat_map(artists).collect()
}

/// Albums of the `album` list, without repeated (id, artist) pairs.
pub(crate) fn albums(value: &Value) -> Vec<Album> {
    let mut seen = HashSet::new();
    list(value, "album")
        .iter()
        .filter_map(album)
        .filter(|a| seen.insert((a.id.clone(), a.artist_id.clone())))
        .collect()
}

/// Songs of the list named `key`.
pub(crate) fn songs(value: &Value, key: &str) -> Vec<Song> {
    list(value, key).iter().filter_map(song).collect()
}

/// Playlists of the `playlist` list.
pub(crate) fn playlists(value: &Value) -> Vec<Playlist> {
    list(value, "playlist")
        .iter()
        .filter_map(playlist)
        .collect()
}

/// The three lists of a search result.
pub(crate) fn search_results(value: &Value) -> SearchResults {
    SearchResults {
        artists: artists(value),
        albums: albums(value),
        songs: songs(value, "song"),
    }
}
