//! Read-only smoke run against a real server. Prints no URL or credential.

use rusonic_cli_domain::{AlbumOrder, MusicSource, SourceError};
use rusonic_cli_subsonic::SubsonicSource;
use secrecy::SecretString;

fn var(name: &str) -> Result<String, SourceError> {
    std::env::var(name).map_err(|_| SourceError::Network(format!("{name} is not set").into()))
}

#[tokio::main]
async fn main() -> Result<(), SourceError> {
    let source = SubsonicSource::new(
        &var("AIRSONIC_URL")?,
        &var("AIRSONIC_USER")?,
        SecretString::from(var("AIRSONIC_PASSWORD")?),
    )?;
    source.ping().await?;
    println!("ping: ok");
    let artists = source.artists().await?;
    println!("artists: {}", artists.len());
    if let Some(a) = artists.first() {
        let albums = source.artist_albums(&a.id).await;
        println!("first artist albums: {:?}", albums.map(|v| v.len()));
    }
    let albums = source.albums(AlbumOrder::Newest, 0, 3).await?;
    for a in &albums {
        println!("album: {} - {:?}", a.name, a.artist);
    }
    let mut songs = Vec::new();
    if let Some(a) = albums.first() {
        songs = source.album_songs(&a.id).await?;
    }
    for s in &songs {
        println!("  song: {:?} {} [{:?}]", s.track, s.title, s.suffix);
    }
    let query: String = songs
        .first()
        .map_or("a".to_owned(), |s| s.title.chars().take(4).collect());
    let found = source.search(&query).await?;
    println!(
        "search: {} artists, {} albums, {} songs",
        found.artists.len(),
        found.albums.len(),
        found.songs.len()
    );
    println!("random: {}", source.random_songs(10).await?.len());
    let playlists = source.playlists().await?;
    println!("playlists: {}", playlists.len());
    if let Some(p) = playlists.first() {
        let entries = source.playlist_songs(&p.id).await;
        println!("first playlist songs: {:?}", entries.map(|v| v.len()));
    }
    let cover = songs
        .first()
        .and_then(|s| s.cover.clone())
        .or_else(|| albums.iter().find_map(|a| a.cover.clone()));
    if let Some(id) = cover {
        println!(
            "cover bytes: {:?}",
            source.cover(&id, 300).await.map(|b| b.len())
        );
    }
    if let Some(a) = albums.iter().find_map(|a| a.cover.as_ref()) {
        println!(
            "album cover bytes: {:?}",
            source.cover(a, 300).await.map(|b| b.len())
        );
    }
    if let Some(song) = songs.first() {
        let response = reqwest::Client::new()
            .get(source.stream_url(song).expose())
            .header("Range", "bytes=0-99")
            .send()
            .await
            .map_err(|e| SourceError::Network(e.without_url().to_string().into()))?;
        let content_type = response.headers().get("content-type");
        println!("stream: {} {:?}", response.status().as_u16(), content_type);
    }
    Ok(())
}
