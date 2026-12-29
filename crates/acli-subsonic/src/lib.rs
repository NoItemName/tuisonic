//! Subsonic API client: HTTP, auth, XML/JSON decoding and server profiles.

mod decode;
mod http;
mod map;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use acli_domain::{
    Album, AlbumId, AlbumOrder, Artist, ArtistId, CoverId, Directory, FolderId, MusicFolder,
    MusicFolderId, MusicSource, Playlist, PlaylistId, Reason, SearchResults, SecretUrl, Song,
    SourceError,
};
use async_trait::async_trait;
use secrecy::SecretString;
use serde_json::Value;

use crate::http::{Body, Http};
use crate::map::child;

/// Largest page the API allows for album listings.
const MAX_PAGE: u32 = 500;

/// A music library served over the Subsonic API.
pub struct SubsonicSource {
    http: Http,
    no_get_artists: AtomicBool,
    no_search3: AtomicBool,
    no_random_songs: AtomicBool,
}

impl SubsonicSource {
    /// Prepares a connection to the server at `base_url`. Performs no request.
    pub fn new(
        base_url: &str,
        username: &str,
        password: SecretString,
    ) -> Result<Self, SourceError> {
        Ok(Self {
            http: Http::new(base_url, username, password)?,
            no_get_artists: AtomicBool::new(false),
            no_search3: AtomicBool::new(false),
            no_random_songs: AtomicBool::new(false),
        })
    }

    /// Calls `primary`, or `fallback` once the server is known not to implement it.
    async fn get_or(
        &self,
        missing: &AtomicBool,
        primary: (&str, &[(&str, &str)]),
        fallback: (&str, &[(&str, &str)]),
    ) -> Result<(Value, bool), SourceError> {
        if !missing.load(Ordering::Relaxed) {
            match self.http.get(primary.0, primary.1).await {
                Err(SourceError::Unsupported) => {}
                result => return result.map(|v| (v, false)),
            }
        }
        let value = self.http.get(fallback.0, fallback.1).await?;
        missing.store(true, Ordering::Relaxed);
        Ok((value, true))
    }

    /// Random songs for servers without `getRandomSongs`: whole random albums.
    async fn random_from_albums(&self, size: u32) -> Result<Vec<Song>, SourceError> {
        let wanted = usize::try_from(size).unwrap_or(usize::MAX);
        let albums = self
            .albums(AlbumOrder::Random, 0, size.min(MAX_PAGE))
            .await?;
        let mut seen = HashSet::new();
        let mut songs = Vec::new();
        for album in albums {
            if songs.len() >= wanted {
                break;
            }
            if !seen.insert(album.id.clone()) {
                continue;
            }
            match self.album_songs(&album.id).await {
                Ok(found) => songs.extend(found),
                Err(SourceError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
        songs.truncate(wanted);
        Ok(songs)
    }

    async fn cover_once(&self, id: &str, size: &str) -> Result<Vec<u8>, SourceError> {
        let params = [("id", id), ("size", size)];
        match self.http.fetch("getCoverArt", &params).await? {
            Body::Image(bytes) => Ok(bytes),
            Body::Data(_) => Err(SourceError::Decode(Reason::ExpectedImage)),
        }
    }
}

#[async_trait]
impl MusicSource for SubsonicSource {
    async fn ping(&self) -> Result<(), SourceError> {
        self.http.get("ping", &[]).await.map(drop)
    }

    async fn artists(&self) -> Result<Vec<Artist>, SourceError> {
        let (value, fallback) = self
            .get_or(
                &self.no_get_artists,
                ("getArtists", &[]),
                ("getIndexes", &[]),
            )
            .await?;
        let key = if fallback { "indexes" } else { "artists" };
        Ok(map::indexed_artists(child(&value, key)))
    }

    async fn artist_albums(&self, id: &ArtistId) -> Result<Vec<Album>, SourceError> {
        let value = self.http.get("getArtist", &[("id", id.as_str())]).await?;
        Ok(map::albums(child(&value, "artist")))
    }

    async fn albums(
        &self,
        order: AlbumOrder,
        offset: u32,
        size: u32,
    ) -> Result<Vec<Album>, SourceError> {
        let kind = match order {
            AlbumOrder::Newest => "newest",
            AlbumOrder::Random => "random",
            AlbumOrder::ByName => "alphabeticalByName",
        };
        let (offset, size) = (offset.to_string(), size.min(MAX_PAGE).to_string());
        let params = [("type", kind), ("size", &size), ("offset", &offset)];
        let value = self.http.get("getAlbumList2", &params).await?;
        Ok(map::albums(child(&value, "albumList2")))
    }

    async fn album_songs(&self, id: &AlbumId) -> Result<Vec<Song>, SourceError> {
        let value = self.http.get("getAlbum", &[("id", id.as_str())]).await?;
        Ok(map::songs(child(&value, "album"), "song"))
    }

    async fn search(&self, query: &str) -> Result<SearchResults, SourceError> {
        let (value, fallback) = self
            .get_or(
                &self.no_search3,
                (
                    "search3",
                    &[
                        ("query", query),
                        ("artistCount", "20"),
                        ("albumCount", "20"),
                        ("songCount", "50"),
                    ],
                ),
                ("search", &[("query", query), ("count", "50")]),
            )
            .await?;
        let key = if fallback {
            "searchResult2"
        } else {
            "searchResult3"
        };
        let mut results = map::search_results(child(&value, key));
        results.artists.truncate(20);
        results.albums.truncate(20);
        results.songs.truncate(50);
        Ok(results)
    }

    async fn random_songs(&self, size: u32) -> Result<Vec<Song>, SourceError> {
        if !self.no_random_songs.load(Ordering::Relaxed) {
            let count = size.min(MAX_PAGE).to_string();
            match self.http.get("getRandomSongs", &[("size", &count)]).await {
                Err(SourceError::Unsupported) => {}
                result => {
                    return result.map(|v| map::songs(child(&v, "randomSongs"), "song"));
                }
            }
        }
        let songs = self.random_from_albums(size).await?;
        self.no_random_songs.store(true, Ordering::Relaxed);
        Ok(songs)
    }

    async fn playlists(&self) -> Result<Vec<Playlist>, SourceError> {
        let value = self.http.get("getPlaylists", &[]).await?;
        Ok(map::playlists(child(&value, "playlists")))
    }

    async fn playlist_songs(&self, id: &PlaylistId) -> Result<Vec<Song>, SourceError> {
        let value = self.http.get("getPlaylist", &[("id", id.as_str())]).await?;
        Ok(map::songs(child(&value, "playlist"), "entry"))
    }

    async fn cover(&self, id: &CoverId, size: u32) -> Result<Vec<u8>, SourceError> {
        let size = size.to_string();
        let result = self.cover_once(id.as_str(), &size).await;
        match (result, id.as_str().strip_prefix("al-")) {
            (Err(SourceError::NotFound | SourceError::Unsupported), Some(bare)) => {
                self.cover_once(bare, &size).await
            }
            (result, _) => result,
        }
    }

    fn stream_url(&self, song: &Song) -> SecretUrl {
        SecretUrl::new(self.http.url("stream", &[("id", song.id.as_str())]))
    }

    async fn music_folders(&self) -> Result<Vec<MusicFolder>, SourceError> {
        let value = self.http.get("getMusicFolders", &[]).await?;
        Ok(map::music_folders(child(&value, "musicFolders")))
    }

    async fn folder_index(&self, root: Option<&MusicFolderId>) -> Result<Directory, SourceError> {
        let params: Vec<_> = root
            .map(|id| ("musicFolderId", id.as_str()))
            .into_iter()
            .collect();
        let value = self.http.get("getIndexes", &params).await?;
        Ok(map::folder_index(child(&value, "indexes")))
    }

    async fn directory(&self, id: &FolderId) -> Result<Directory, SourceError> {
        let params = [("id", id.as_str())];
        let value = self.http.get("getMusicDirectory", &params).await?;
        Ok(map::directory(child(&value, "directory")))
    }
}
