//! Where music comes from.

use std::collections::BTreeSet;
use std::fmt;

use async_trait::async_trait;

use crate::{
    Album, AlbumId, AlbumOrder, Artist, ArtistId, Change, CoverId, Directory, FolderId, Lang,
    Lyrics, MusicFolder, MusicFolderId, Playlist, PlaylistId, PlaylistJob, PlaylistReport, Reason,
    ScanStatus, SearchResults, ServerProfile, Song, SongId, Starred, Target, Track,
};

/// A signed URL. It works as a credential, so `Debug` never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretUrl(String);

impl SecretUrl {
    /// Wraps a signed URL.
    pub fn new(url: impl Into<String>) -> Self {
        Self(url.into())
    }

    /// The real URL. Only hand it to the HTTP client; never log it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretUrl([REDACTED])")
    }
}

/// Errors from a music source. Messages must not contain URLs or credentials.
#[derive(Debug, Clone, thiserror::Error)]
pub enum SourceError {
    /// The server rejected the credentials.
    #[error("wrong user name or password")]
    Auth,
    /// The server does not implement the operation.
    #[error("not supported by this server")]
    Unsupported,
    /// The user may not do this.
    #[error("your user is not allowed to do this")]
    Forbidden,
    /// The item does not exist.
    #[error("not found")]
    NotFound,
    /// The server could not be reached.
    #[error("network error: {0}")]
    Network(Reason),
    /// The server reported another error.
    #[error("server error {code}: {message}")]
    Server {
        /// Subsonic error code.
        code: i32,
        /// Message from the server.
        message: Reason,
    },
    /// The response could not be understood.
    #[error("unexpected response: {0}")]
    Decode(Reason),
}

impl SourceError {
    /// The message for the user in `lang`. In English it is the `Display` text.
    pub fn message(&self, lang: Lang) -> String {
        match lang {
            Lang::En => self.to_string(),
            Lang::Es => match self {
                Self::Auth => "usuario o contraseña incorrectos".to_owned(),
                Self::Unsupported => "este servidor no lo admite".to_owned(),
                Self::Forbidden => "tu usuario no tiene permiso para hacerlo".to_owned(),
                Self::NotFound => "no se encontró".to_owned(),
                Self::Network(why) => format!("error de red: {}", why.message(lang)),
                Self::Server { code, message } => {
                    format!("error del servidor {code}: {}", message.message(lang))
                }
                Self::Decode(why) => format!("respuesta inesperada: {}", why.message(lang)),
            },
        }
    }
}

/// A music library.
#[async_trait]
pub trait MusicSource: Send + Sync {
    /// Checks connectivity and credentials, and learns what the server can do.
    async fn ping(&self) -> Result<(), SourceError>;
    /// What [`MusicSource::ping`] found out; empty before it.
    fn profile(&self) -> ServerProfile {
        ServerProfile::default()
    }
    /// Tells the server `id` is playing, or, with `submission`, that it was
    /// listened to.
    async fn scrobble(&self, id: &SongId, submission: bool) -> Result<(), SourceError> {
        let _ = (id, submission);
        Err(SourceError::Unsupported)
    }
    /// The words of a song; `None` when there are none.
    async fn lyrics(&self, song: &Song) -> Result<Option<Lyrics>, SourceError> {
        let _ = song;
        Ok(None)
    }
    /// Asks the server to scan its library. Only on the user's say-so.
    async fn start_scan(&self) -> Result<ScanStatus, SourceError> {
        Err(SourceError::Unsupported)
    }
    /// How the library scan is going.
    async fn scan_status(&self) -> Result<ScanStatus, SourceError> {
        Err(SourceError::Unsupported)
    }
    /// All artists, in server order.
    async fn artists(&self) -> Result<Vec<Artist>, SourceError>;
    /// Albums of one artist.
    async fn artist_albums(&self, id: &ArtistId) -> Result<Vec<Album>, SourceError>;
    /// One page of albums.
    async fn albums(
        &self,
        order: AlbumOrder,
        offset: u32,
        size: u32,
    ) -> Result<Vec<Album>, SourceError>;
    /// Songs of one album, in playing order.
    async fn album_songs(&self, id: &AlbumId) -> Result<Vec<Song>, SourceError>;
    /// The user's favorites.
    async fn starred(&self) -> Result<Starred, SourceError> {
        Err(SourceError::Unsupported)
    }
    /// Stars or rates one item. It writes on the server: only on the user's
    /// say-so.
    async fn mark(&self, target: &Target, change: Change) -> Result<(), SourceError> {
        let _ = (target, change);
        Err(SourceError::Unsupported)
    }
    /// Creates or changes a playlist, and reads it again to check. It writes
    /// on the server: only on the user's say-so. An error means that nothing
    /// was sent.
    async fn write_playlist(&self, job: PlaylistJob) -> Result<PlaylistReport, SourceError> {
        let _ = job;
        Err(SourceError::Unsupported)
    }
    /// Searches the whole library.
    async fn search(&self, query: &str) -> Result<SearchResults, SourceError>;
    /// Random songs.
    async fn random_songs(&self, size: u32) -> Result<Vec<Song>, SourceError>;
    /// Playlists visible to the user.
    async fn playlists(&self) -> Result<Vec<Playlist>, SourceError>;
    /// Songs of one playlist.
    async fn playlist_songs(&self, id: &PlaylistId) -> Result<Vec<Song>, SourceError>;
    /// Encoded cover image (JPEG or PNG) of about `size` pixels.
    async fn cover(&self, id: &CoverId, size: u32) -> Result<Vec<u8>, SourceError>;
    /// URL of the original audio file. Performs no request.
    fn stream_url(&self, song: &Song) -> SecretUrl;

    /// What to play for `song`: the original, unless the source was set up to
    /// transcode. Performs no request.
    fn track(&self, token: u64, song: &Song) -> Track {
        Track {
            token,
            url: self.stream_url(song),
            suffix: song.suffix.clone(),
            transcode: None,
            duration: song.duration,
            replay_gain: song.replay_gain,
        }
    }

    /// Leaves these library roots out of artists, albums, search and random
    /// songs from now on. Performs no request; sources without roots ignore it.
    fn hide_folders(&self, hidden: &BTreeSet<String>) {
        let _ = hidden;
    }

    /// The server's library roots. This and the other folder operations are
    /// unsupported unless the source implements them.
    async fn music_folders(&self) -> Result<Vec<MusicFolder>, SourceError> {
        Err(SourceError::Unsupported)
    }

    /// The top level of one library root, or of all of them with `None`.
    async fn folder_index(&self, root: Option<&MusicFolderId>) -> Result<Directory, SourceError> {
        let _ = root;
        Err(SourceError::Unsupported)
    }

    /// The contents of one directory.
    async fn directory(&self, id: &FolderId) -> Result<Directory, SourceError> {
        let _ = id;
        Err(SourceError::Unsupported)
    }
}
