//! Subsonic API client: HTTP, auth, XML/JSON decoding and server profiles.

mod decode;
mod http;
mod map;
mod playlists;
mod profile;
mod roots;

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rusonic_cli_domain::{
    Album, AlbumId, AlbumOrder, Artist, ArtistId, Change, CoverId, Directory, FolderId, Format,
    Lyrics, MusicFolder, MusicFolderId, MusicSource, Playlist, PlaylistId, PlaylistJob,
    PlaylistReport, Reason, ScanStatus, SearchResults, SecretUrl, ServerProfile, Song, SongId,
    SourceError, Starred, Target, Track, Transcode,
};
use async_trait::async_trait;
use futures_util::future::try_join_all;
use secrecy::SecretString;
use serde_json::Value;

use crate::http::{Body, Http};
use crate::map::child;
use crate::roots::{Catalogue, Hidden, interleave, lock, shuffle};

/// Largest page the API allows for album listings.
const MAX_PAGE: u32 = 500;
/// Folders of the hidden roots read at the same time.
const WALK_AT_ONCE: usize = 8;
/// Rows of each kind kept from a search.
const ARTISTS_FOUND: usize = 20;
const ALBUMS_FOUND: usize = 20;
const SONGS_FOUND: usize = 50;
const SEARCH3_COUNTS: [(&str, &str); 3] = [
    ("artistCount", "20"),
    ("albumCount", "20"),
    ("songCount", "50"),
];

/// A music library served over the Subsonic API.
pub struct SubsonicSource {
    http: Http,
    no_get_artists: AtomicBool,
    no_search3: AtomicBool,
    no_random_songs: AtomicBool,
    no_starred2: AtomicBool,
    /// Ids of the library roots to leave out.
    hidden: Mutex<BTreeSet<String>>,
    /// The visible albums, as last read.
    catalogue: Mutex<Option<Arc<Catalogue>>>,
    /// The content of the hidden roots, and which roots those were.
    content: Mutex<Option<(Vec<String>, Arc<Hidden>)>>,
    profile: Mutex<ServerProfile>,
    transcoding: Option<Transcoding>,
}

/// What to ask the server to convert songs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transcoding {
    /// Target format. Songs already in it are asked for as they are.
    pub format: Format,
    /// Highest bit rate in kbps.
    pub max_bit_rate: Option<u32>,
}

/// The server's roots, split by whether they are to be shown.
struct Roots {
    shown: Vec<String>,
    hidden: Vec<String>,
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
            no_starred2: AtomicBool::new(false),
            hidden: Mutex::default(),
            catalogue: Mutex::default(),
            content: Mutex::default(),
            profile: Mutex::default(),
            transcoding: None,
        })
    }

    /// Plays transcoded from now on; `None` asks for the original files.
    #[must_use]
    pub fn transcoding(mut self, transcoding: Option<Transcoding>) -> Self {
        self.transcoding = transcoding;
        self
    }

    /// The roots to show and to leave out, or `None` when nothing has to be
    /// left out: nothing is hidden, what was hidden is gone or the server has
    /// no roots to speak of. No shown root means every root is hidden.
    async fn roots(&self) -> Result<Option<Roots>, SourceError> {
        let hidden = lock(&self.hidden).clone();
        if hidden.is_empty() {
            return Ok(None);
        }
        let all = match self.music_folders().await {
            Err(SourceError::Unsupported) => return Ok(None),
            result => result?,
        };
        let (hidden, shown): (Vec<_>, Vec<_>) = all
            .into_iter()
            .map(|root| root.id.0)
            .partition(|id| hidden.contains(id));
        Ok((!hidden.is_empty()).then_some(Roots { shown, hidden }))
    }

    /// What the hidden roots hold, walked folder by folder only the first time.
    async fn content(&self, roots: &Roots) -> Result<Arc<Hidden>, SourceError> {
        let kept = lock(&self.content).clone();
        if let Some((of, content)) = kept
            && of == roots.hidden
        {
            return Ok(content);
        }
        let mut content = Hidden::default();
        let mut pending = Vec::new();
        for root in &roots.hidden {
            let root = MusicFolderId(root.clone());
            content.take(self.folder_index(Some(&root)).await?, &mut pending);
        }
        while !pending.is_empty() {
            let batch = pending.split_off(pending.len().saturating_sub(WALK_AT_ONCE));
            let read = try_join_all(batch.iter().map(|id| self.directory(id))).await?;
            for directory in read {
                content.take(directory, &mut pending);
            }
        }
        let content = Arc::new(content);
        *lock(&self.content) = Some((roots.hidden.clone(), Arc::clone(&content)));
        Ok(content)
    }

    /// One `getAlbumList2` page, and how many rows the server sent.
    async fn album_list(
        &self,
        order: AlbumOrder,
        offset: u32,
        size: u32,
        root: Option<&str>,
    ) -> Result<(Vec<Album>, usize), SourceError> {
        let kind = match order {
            AlbumOrder::Newest => "newest",
            AlbumOrder::Random => "random",
            AlbumOrder::ByName => "alphabeticalByName",
        };
        let (offset, size) = (offset.to_string(), size.min(MAX_PAGE).to_string());
        let mut params = vec![("type", kind), ("size", &size), ("offset", &offset)];
        params.extend(root.map(|id| ("musicFolderId", id)));
        let value = self.http.get("getAlbumList2", &params).await?;
        let list = child(&value, "albumList2");
        Ok((map::albums(list), map::list(list, "album").len()))
    }

    /// Reads pages of one root until there are `wanted` visible albums or
    /// nothing more to read.
    async fn root_albums(
        &self,
        order: AlbumOrder,
        root: &str,
        size: u32,
        wanted: usize,
        content: &Hidden,
    ) -> Result<Vec<Album>, SourceError> {
        let mut albums = Vec::new();
        let mut seen = HashSet::new();
        let mut offset = 0;
        loop {
            let (page, rows) = self.album_list(order, offset, size, Some(root)).await?;
            let before = seen.len();
            seen.extend(page.iter().map(|a| (a.id.clone(), a.artist_id.clone())));
            // A server that ignores the offset would never end.
            let repeated = seen.len() == before;
            albums.extend(page.into_iter().filter(|a| !content.has_whole_album(a)));
            if rows < size as usize || repeated || albums.len() >= wanted {
                return Ok(albums);
            }
            offset += size;
        }
    }

    /// Reads every visible album.
    async fn read_catalogue(&self, roots: &Roots) -> Result<Arc<Catalogue>, SourceError> {
        let content = self.content(roots).await?;
        let mut found = Vec::new();
        for root in &roots.shown {
            found.push(
                self.root_albums(AlbumOrder::ByName, root, MAX_PAGE, usize::MAX, &content)
                    .await?,
            );
        }
        let catalogue = Arc::new(Catalogue::new(roots.shown.clone(), found));
        *lock(&self.catalogue) = Some(Arc::clone(&catalogue));
        Ok(catalogue)
    }

    /// The catalogue of the shown roots, read only if it is not at hand.
    async fn catalogue(&self, roots: &Roots) -> Result<Arc<Catalogue>, SourceError> {
        let kept = lock(&self.catalogue).clone();
        match kept {
            Some(catalogue) if catalogue.roots == roots.shown => Ok(catalogue),
            _ => self.read_catalogue(roots).await,
        }
    }

    /// The artists with something in the shown roots.
    async fn artists_in(&self, roots: &Roots) -> Result<Vec<Artist>, SourceError> {
        if roots.shown.is_empty() {
            return Ok(Vec::new());
        }
        // Before anything is listed: without it nothing may be shown.
        let content = self.content(roots).await?;
        if !self.no_get_artists.load(Ordering::Relaxed) {
            match self.http.get("getArtists", &[]).await {
                Err(SourceError::Unsupported) => {}
                result => {
                    let all = map::indexed_artists(child(&result?, "artists"));
                    // Read again, as the library may have changed since.
                    return Ok(self.read_catalogue(roots).await?.artists(all));
                }
            }
        }
        let mut found = Vec::new();
        for root in &roots.shown {
            let params = [("musicFolderId", root.as_str())];
            let value = self.http.get("getIndexes", &params).await?;
            found.push(map::indexed_artists(child(&value, "indexes")));
        }
        self.no_get_artists.store(true, Ordering::Relaxed);
        let mut artists = interleave(found, |a| a.id.clone());
        // These ids are folders, so the hidden ones can be told apart.
        artists.retain(|a| !content.has_folder(a.id.as_str()));
        artists.sort_by_cached_key(|a| a.name.to_lowercase());
        Ok(artists)
    }

    /// A page of the albums in the shown roots.
    async fn albums_in(
        &self,
        roots: &Roots,
        order: AlbumOrder,
        offset: u32,
        size: u32,
    ) -> Result<Vec<Album>, SourceError> {
        if roots.shown.is_empty() {
            return Ok(Vec::new());
        }
        let content = self.content(roots).await?;
        let size = size.min(MAX_PAGE);
        let (skip, take) = (offset as usize, size as usize);
        match (roots.shown.as_slice(), order) {
            // With nothing to sift, the server's own pages will do.
            ([root], _) if content.no_songs() => {
                Ok(self.album_list(order, offset, size, Some(root)).await?.0)
            }
            (_, AlbumOrder::ByName) => {
                let catalogue = if offset == 0 {
                    self.read_catalogue(roots).await?
                } else {
                    self.catalogue(roots).await?
                };
                Ok(catalogue
                    .albums
                    .iter()
                    .skip(skip)
                    .take(take)
                    .cloned()
                    .collect())
            }
            (_, AlbumOrder::Random) => {
                let mut albums = self.catalogue(roots).await?.albums.clone();
                shuffle(&mut albums);
                albums.truncate(take);
                Ok(albums)
            }
            (_, AlbumOrder::Newest) => {
                let wanted = offset.saturating_add(size).min(MAX_PAGE);
                let page = if content.no_songs() { wanted } else { MAX_PAGE };
                let mut found = Vec::new();
                for root in &roots.shown {
                    found.push(
                        self.root_albums(order, root, page, wanted as usize, &content)
                            .await?,
                    );
                }
                let all = interleave(found, |a| (a.id.clone(), a.artist_id.clone()));
                Ok(all.into_iter().skip(skip).take(take).collect())
            }
        }
    }

    /// Searches the shown roots.
    async fn search_in(&self, roots: &Roots, query: &str) -> Result<SearchResults, SourceError> {
        if roots.shown.is_empty() {
            return Ok(SearchResults::default());
        }
        let content = self.content(roots).await?;
        let mut found = Vec::new();
        if !self.no_search3.load(Ordering::Relaxed) {
            for root in &roots.shown {
                let mut params = vec![("query", query), ("musicFolderId", root.as_str())];
                params.extend(SEARCH3_COUNTS);
                match self.http.get("search3", &params).await {
                    Err(SourceError::Unsupported) => break,
                    result => {
                        found.push(map::search_results(child(&result?, "searchResult3")));
                    }
                }
            }
        }
        if found.is_empty() {
            // The old `search` takes no root: what it finds is sifted here.
            let params = [("query", query), ("count", "50")];
            let value = self.http.get("search", &params).await?;
            self.no_search3.store(true, Ordering::Relaxed);
            let mut results = map::search_results(child(&value, "searchResult2"));
            let catalogue = self.catalogue(roots).await?;
            results.artists = catalogue.artists(results.artists);
            results.albums.retain(|a| catalogue.has_album(&a.id));
            results
                .songs
                .retain(|s| catalogue.has_song(s) && !content.has_song(s));
            return Ok(results);
        }
        let (mut artists, mut albums, mut songs) = (Vec::new(), Vec::new(), Vec::new());
        for results in found {
            artists.push(results.artists);
            albums.push(results.albums);
            songs.push(results.songs);
        }
        let mut results = SearchResults {
            artists: interleave(artists, |a| a.id.clone()),
            albums: interleave(albums, |a| (a.id.clone(), a.artist_id.clone())),
            songs: interleave(songs, |s| s.id.clone()),
        };
        if !content.no_songs() {
            results.artists = self.catalogue(roots).await?.artists(results.artists);
            results.albums.retain(|a| !content.has_whole_album(a));
            results.songs.retain(|s| !content.has_song(s));
        }
        Ok(results)
    }

    /// The favorites of one root, or of all of them with `None`.
    async fn starred_of(&self, root: Option<&str>) -> Result<Starred, SourceError> {
        let params: Vec<_> = root.map(|id| ("musicFolderId", id)).into_iter().collect();
        if !self.no_starred2.load(Ordering::Relaxed) {
            match self.http.get("getStarred2", &params).await {
                Err(SourceError::Unsupported) => {}
                result => {
                    let found = map::search_results(child(&result?, "starred2"));
                    // Airsonic keeps the stars of directories apart, and lists them
                    // only here.
                    let mut folders = match self.http.get("getStarred", &params).await {
                        Ok(value) => map::starred_folders(child(&value, "starred")).folders,
                        Err(SourceError::Unsupported) => Vec::new(),
                        Err(error) => return Err(error),
                    };
                    // Others repeat the same items. The id alone may be of something
                    // else.
                    folders.retain(|f| {
                        let same = |id: &str, name: &str| f.id.as_str() == id && f.name == name;
                        !found.artists.iter().any(|a| same(a.id.as_str(), &a.name))
                            && !found.albums.iter().any(|a| same(a.id.as_str(), &a.name))
                    });
                    return Ok(Starred { folders, found });
                }
            }
        }
        let value = self.http.get("getStarred", &params).await?;
        self.no_starred2.store(true, Ordering::Relaxed);
        Ok(map::starred_folders(child(&value, "starred")))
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
        let answer = self.http.get("ping", &[]).await?;
        let found = profile::read(&self.http, &answer).await;
        *lock(&self.profile) = found;
        Ok(())
    }

    fn profile(&self) -> ServerProfile {
        lock(&self.profile).clone()
    }

    async fn scrobble(&self, id: &SongId, submission: bool) -> Result<(), SourceError> {
        let submission = if submission { "true" } else { "false" };
        let params = [("id", id.as_str()), ("submission", submission)];
        self.http.get("scrobble", &params).await?;
        Ok(())
    }

    async fn lyrics(&self, song: &Song) -> Result<Option<Lyrics>, SourceError> {
        let id = song.id.as_str();
        if self.profile().synced_lyrics() {
            match self.http.get("getLyricsBySongId", &[("id", id)]).await {
                Err(SourceError::Unsupported) => {}
                Err(SourceError::NotFound) => {}
                result => {
                    if let Some(found) = map::structured_lyrics(child(&result?, "lyricsList")) {
                        return Ok(Some(found));
                    }
                }
            }
        }
        // The standard way goes by names; `id` is for servers that take it.
        let params = [
            ("artist", song.artist.as_deref().unwrap_or_default()),
            ("title", song.title.as_str()),
            ("id", id),
        ];
        match self.http.get("getLyrics", &params).await {
            Err(SourceError::Unsupported | SourceError::NotFound) => Ok(None),
            result => Ok(map::plain_lyrics(child(&result?, "lyrics"))),
        }
    }

    async fn start_scan(&self) -> Result<ScanStatus, SourceError> {
        profile::scan(&self.http, "startScan").await
    }

    async fn scan_status(&self) -> Result<ScanStatus, SourceError> {
        let status = profile::scan(&self.http, "getScanStatus").await?;
        if !status.scanning {
            // What was read before the scan no longer holds.
            *lock(&self.catalogue) = None;
            *lock(&self.content) = None;
        }
        Ok(status)
    }

    fn hide_folders(&self, hidden: &BTreeSet<String>) {
        let mut current = lock(&self.hidden);
        if *current != *hidden {
            current.clone_from(hidden);
            *lock(&self.catalogue) = None;
            *lock(&self.content) = None;
        }
    }

    async fn artists(&self) -> Result<Vec<Artist>, SourceError> {
        if let Some(roots) = self.roots().await? {
            return self.artists_in(&roots).await;
        }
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
        let mut albums = map::albums(child(&value, "artist"));
        if let Some(roots) = self.roots().await? {
            let catalogue = self.catalogue(&roots).await?;
            albums.retain(|a| catalogue.has_album(&a.id));
        }
        Ok(albums)
    }

    async fn albums(
        &self,
        order: AlbumOrder,
        offset: u32,
        size: u32,
    ) -> Result<Vec<Album>, SourceError> {
        if let Some(roots) = self.roots().await? {
            return self.albums_in(&roots, order, offset, size).await;
        }
        Ok(self.album_list(order, offset, size, None).await?.0)
    }

    async fn album_songs(&self, id: &AlbumId) -> Result<Vec<Song>, SourceError> {
        let value = self.http.get("getAlbum", &[("id", id.as_str())]).await?;
        let mut songs = map::songs(child(&value, "album"), "song");
        if let Some(roots) = self.roots().await? {
            if roots.shown.is_empty() {
                return Ok(Vec::new());
            }
            let content = self.content(&roots).await?;
            songs.retain(|s| !content.has_song(s));
        }
        Ok(songs)
    }

    async fn starred(&self) -> Result<Starred, SourceError> {
        let Some(roots) = self.roots().await? else {
            return self.starred_of(None).await;
        };
        if roots.shown.is_empty() {
            return Ok(Starred::default());
        }
        let content = self.content(&roots).await?;
        let (mut folders, mut artists) = (Vec::new(), Vec::new());
        let (mut albums, mut songs) = (Vec::new(), Vec::new());
        for root in &roots.shown {
            let found = self.starred_of(Some(root)).await?;
            folders.push(found.folders);
            artists.push(found.found.artists);
            albums.push(found.found.albums);
            songs.push(found.found.songs);
        }
        let mut starred = Starred {
            folders: interleave(folders, |f| f.id.clone()),
            found: SearchResults {
                artists: interleave(artists, |a| a.id.clone()),
                albums: interleave(albums, |a| (a.id.clone(), a.artist_id.clone())),
                songs: interleave(songs, |s| s.id.clone()),
            },
        };
        // A server may ignore the root: the hidden content is sifted anyway.
        starred
            .folders
            .retain(|f| !content.has_folder(f.id.as_str()));
        if !content.no_songs() {
            let found = &mut starred.found;
            if !found.artists.is_empty() {
                let all = std::mem::take(&mut found.artists);
                found.artists = self.catalogue(&roots).await?.artists(all);
            }
            found.albums.retain(|a| !content.has_whole_album(a));
            found.songs.retain(|s| !content.has_song(s));
        }
        Ok(starred)
    }

    async fn mark(&self, target: &Target, change: Change) -> Result<(), SourceError> {
        // Artists read from `getIndexes`, and albums found by `search`, are
        // directories.
        let key_unless = |old: &AtomicBool, key| {
            if old.load(Ordering::Relaxed) {
                "id"
            } else {
                key
            }
        };
        let artist = key_unless(&self.no_get_artists, "artistId");
        let album = key_unless(&self.no_search3, "albumId");
        let (key, id) = match target {
            Target::Song(id) => ("id", id.as_str()),
            Target::Folder(id) => ("id", id.as_str()),
            Target::Album(id) => (album, id.as_str()),
            Target::Artist(id) => (artist, id.as_str()),
        };
        let stars;
        let (endpoint, params) = match change {
            Change::Star(true) => ("star", vec![(key, id)]),
            Change::Star(false) => ("unstar", vec![(key, id)]),
            Change::Rate(n) if target.rateable() => {
                stars = n.to_string();
                ("setRating", vec![("id", id), ("rating", stars.as_str())])
            }
            Change::Rate(_) => return Err(SourceError::Unsupported),
        };
        self.http
            .get(endpoint, &params)
            .await
            .map_err(profile::forbidden)?;
        // The albums kept still have the old mark.
        if matches!(target, Target::Album(_)) {
            *lock(&self.catalogue) = None;
        }
        Ok(())
    }

    async fn search(&self, query: &str) -> Result<SearchResults, SourceError> {
        let mut results = if let Some(roots) = self.roots().await? {
            self.search_in(&roots, query).await?
        } else {
            let mut params = vec![("query", query)];
            params.extend(SEARCH3_COUNTS);
            let (value, fallback) = self
                .get_or(
                    &self.no_search3,
                    ("search3", &params),
                    ("search", &[("query", query), ("count", "50")]),
                )
                .await?;
            let key = if fallback {
                "searchResult2"
            } else {
                "searchResult3"
            };
            map::search_results(child(&value, key))
        };
        results.artists.truncate(ARTISTS_FOUND);
        results.albums.truncate(ALBUMS_FOUND);
        results.songs.truncate(SONGS_FOUND);
        Ok(results)
    }

    async fn random_songs(&self, size: u32) -> Result<Vec<Song>, SourceError> {
        let roots = self.roots().await?;
        if roots.as_ref().is_some_and(|r| r.shown.is_empty()) {
            return Ok(Vec::new());
        }
        let content = match &roots {
            Some(roots) => self.content(roots).await?,
            None => Arc::default(),
        };
        let wanted = size.min(MAX_PAGE) as usize;
        if !self.no_random_songs.load(Ordering::Relaxed) {
            // Some of what comes may have to be left out, so more is asked for.
            let count = if content.no_songs() {
                size.min(MAX_PAGE)
            } else {
                MAX_PAGE
            };
            let count = count.to_string();
            // One request per shown root, or a single one over everything.
            let asked = match &roots {
                Some(roots) => roots.shown.iter().map(Some).collect(),
                None => vec![None],
            };
            let mut found = Vec::new();
            for root in asked {
                let mut params = vec![("size", count.as_str())];
                params.extend(root.map(|id| ("musicFolderId", id.as_str())));
                match self.http.get("getRandomSongs", &params).await {
                    Err(SourceError::Unsupported) => break,
                    result => found.push(map::songs(child(&result?, "randomSongs"), "song")),
                }
            }
            if !found.is_empty() {
                let several = found.len() > 1;
                let mut songs = interleave(found, |s| s.id.clone());
                songs.retain(|s| !content.has_song(s));
                if several {
                    shuffle(&mut songs);
                }
                songs.truncate(wanted);
                return Ok(songs);
            }
        }
        let songs = self.random_from_albums(size).await?;
        self.no_random_songs.store(true, Ordering::Relaxed);
        Ok(songs)
    }

    async fn playlists(&self) -> Result<Vec<Playlist>, SourceError> {
        let value = self.http.get("getPlaylists", &[]).await?;
        Ok(map::playlists(
            child(&value, "playlists"),
            self.http.username(),
        ))
    }

    async fn write_playlist(&self, job: PlaylistJob) -> Result<PlaylistReport, SourceError> {
        self.write(job).await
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

    fn track(&self, token: u64, song: &Song) -> Track {
        let mut track = Track {
            token,
            url: self.stream_url(song),
            suffix: song.suffix.clone(),
            transcode: None,
            duration: song.duration,
            replay_gain: song.replay_gain,
        };
        let Some(Transcoding {
            format,
            max_bit_rate,
        }) = self.transcoding
        else {
            return track;
        };
        let same = song.suffix.as_deref().is_some_and(|s| format.is_suffix(s));
        let over = max_bit_rate.is_some_and(|max| song.bit_rate.is_some_and(|rate| rate > max));
        if same && !over {
            return track;
        }
        let max = max_bit_rate.map(|max| max.to_string());
        let mut params = vec![("id", song.id.as_str()), ("format", format.name())];
        params.extend(max.as_deref().map(|max| ("maxBitRate", max)));
        track.url = SecretUrl::new(self.http.url("stream", &params));
        track.suffix = Some(format.name().to_owned());
        track.transcode = Some(Transcode {
            format,
            // Asked for its own format, a server may send the file as it is,
            // ignoring the offset with no way to tell.
            offset_param: lock(&self.profile)
                .transcode_offset_param()
                .filter(|_| !same),
        });
        track
    }

    async fn music_folders(&self) -> Result<Vec<MusicFolder>, SourceError> {
        let value = self.http.get("getMusicFolders", &[]).await?;
        Ok(map::music_folders(child(&value, "musicFolders")))
    }

    async fn folder_index(&self, root: Option<&MusicFolderId>) -> Result<Directory, SourceError> {
        // The real folders of a root come from its directory, so that the
        // folders are the ones on disk and not the artist tags. Servers that
        // do not answer for a root fall back to the artist index.
        if let Some(id) = root {
            match self.directory(&FolderId(id.as_str().to_owned())).await {
                Ok(directory) => return Ok(directory),
                Err(SourceError::NotFound | SourceError::Unsupported) => {}
                Err(e) => return Err(e),
            }
        }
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
