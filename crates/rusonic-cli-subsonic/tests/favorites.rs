//! What starring, rating and reading the favorites ask the server for.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeSet;

use common::*;
use rusonic_cli_domain::{
    AlbumId, ArtistId, Change, FolderId, MusicSource, SongId, SourceError, Target,
};
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn song(id: &str) -> Target {
    Target::Song(SongId(id.into()))
}

fn pairs(query: &[(String, String)]) -> Vec<(&str, &str)> {
    let signing = ["u", "t", "s", "v", "c", "f"];
    query
        .iter()
        .filter(|(k, _)| !signing.contains(&k.as_str()))
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

#[tokio::test]
async fn each_kind_is_starred_by_its_own_parameter() {
    let server = MockServer::start().await;
    on(&server, "star", ok("")).await;
    on(&server, "unstar", ok("")).await;
    let source = source(&server);
    let targets = [
        song("s1"),
        Target::Album(AlbumId("al1".into())),
        Target::Artist(ArtistId("ar1".into())),
        Target::Folder(FolderId("d1".into())),
    ];
    for target in &targets {
        source.mark(target, Change::Star(true)).await.unwrap();
    }
    source.mark(&targets[0], Change::Star(false)).await.unwrap();

    let starred = queries(&server, "star").await;
    let sent: Vec<_> = starred.iter().map(|q| pairs(q)).collect();
    assert_eq!(
        sent,
        [
            [("id", "s1")],
            [("albumId", "al1")],
            [("artistId", "ar1")],
            [("id", "d1")]
        ]
    );
    assert_eq!(pairs(&queries(&server, "unstar").await[0]), [("id", "s1")]);
}

#[tokio::test]
async fn songs_and_folders_are_rated_and_tag_albums_never_are() {
    let server = MockServer::start().await;
    on(&server, "setRating", ok("")).await;
    let source = source(&server);
    source.mark(&song("s1"), Change::Rate(4)).await.unwrap();
    let folder = Target::Folder(FolderId("d1".into()));
    source.mark(&folder, Change::Rate(0)).await.unwrap();
    for target in [
        Target::Album(AlbumId("1".into())),
        Target::Artist(ArtistId("1".into())),
    ] {
        let refused = source.mark(&target, Change::Rate(5)).await;
        assert!(matches!(refused, Err(SourceError::Unsupported)));
    }

    let sent = queries(&server, "setRating").await;
    assert_eq!(sent.len(), 2);
    assert_eq!(pairs(&sent[0]), [("id", "s1"), ("rating", "4")]);
    assert_eq!(pairs(&sent[1]), [("id", "d1"), ("rating", "0")]);
}

#[tokio::test]
async fn refusals_are_told_apart() {
    let server = MockServer::start().await;
    on(&server, "star", failed(50, "not yours")).await;
    let source = source(&server);
    let forbidden = source.mark(&song("s"), Change::Star(true)).await;
    assert!(matches!(forbidden, Err(SourceError::Forbidden)));
    // Nothing answers for `unstar`.
    let missing = source.mark(&song("s"), Change::Star(false)).await;
    assert!(matches!(missing, Err(SourceError::Unsupported)));
}

#[tokio::test]
async fn favorites_and_ratings_are_read() {
    let server = MockServer::start().await;
    on(
        &server,
        "getStarred2",
        ok(r#""starred2":{
            "artist":[{"id":"ar1","name":"Ana","starred":"2020-01-01T00:00:00Z"}],
            "album":[{"id":"al1","name":"One","artistId":"ar1","starred":"x","userRating":"3"}],
            "song":[{"id":"s1","title":"Uno","artistId":"ar1","starred":"x","userRating":5},
                    {"id":"s2","title":"Dos","userRating":0},
                    {"id":"s3","title":"Tres","userRating":9,"starred":""}]}"#),
    )
    .await;
    let starred = source(&server).starred().await.unwrap();
    assert!(starred.folders.is_empty());
    assert!(starred.found.artists[0].mark.starred);
    assert_eq!(starred.found.albums[0].mark.rating, Some(3));
    let marks: Vec<_> = starred.found.songs.iter().map(|s| s.mark).collect();
    assert_eq!(marks[0].rating, Some(5));
    assert!(marks[0].starred);
    assert_eq!(
        starred.found.songs[0].artist_id,
        Some(ArtistId("ar1".into()))
    );
    assert_eq!((marks[1].rating, marks[2].rating), (None, None));
    assert!(!marks[1].starred && !marks[2].starred);
}

#[tokio::test]
async fn without_get_starred2_the_directories_are_listed() {
    let server = MockServer::start().await;
    on(&server, "getStarred2", ResponseTemplate::new(404)).await;
    on(
        &server,
        "getStarred",
        ok(r#""starred":{
            "artist":{"id":"d1","name":"Ana","starred":"x"},
            "album":[{"id":"d2","title":"One","isDir":true,"starred":"x","userRating":2}],
            "song":{"id":"s1","title":"Uno","starred":"x"}}"#),
    )
    .await;
    let source = source(&server);
    for _ in 0..2 {
        let starred = source.starred().await.unwrap();
        let names: Vec<_> = starred.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Ana", "One"]);
        assert_eq!(starred.folders[1].mark.rating, Some(2));
        assert_eq!(starred.found.songs.len(), 1);
        assert!(starred.found.albums.is_empty());
    }
    // Asked once: the server is then known not to have it.
    assert_eq!(queries(&server, "getStarred2").await.len(), 1);
}

#[tokio::test]
async fn artists_read_from_the_folders_are_starred_as_folders() {
    let server = MockServer::start().await;
    on(&server, "getArtists", ResponseTemplate::new(404)).await;
    on(&server, "getIndexes", ok(r#""indexes":{}"#)).await;
    on(&server, "star", ok("")).await;
    let source = source(&server);
    source.artists().await.unwrap();
    let artist = Target::Artist(ArtistId("d9".into()));
    source.mark(&artist, Change::Star(true)).await.unwrap();
    assert_eq!(pairs(&queries(&server, "star").await[0]), [("id", "d9")]);
}

#[tokio::test]
async fn hidden_folders_are_left_out_of_the_favorites() {
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicFolders",
        ok(r#""musicFolders":{"musicFolder":[{"id":1},{"id":2}]}"#),
    )
    .await;
    Mock::given(path("/rest/getIndexes"))
        .and(query_param("musicFolderId", "2"))
        .respond_with(ok(
            r#""indexes":{"child":[{"id":"hidden","albumId":"gone"}]}"#,
        ))
        .mount(&server)
        .await;
    // A server that ignores the root and repeats everything.
    on(
        &server,
        "getStarred2",
        ok(r#""starred2":{
            "artist":[{"id":"ar2","name":"Nobody"}],
            "album":[{"id":"gone","name":"Gone","songCount":1},{"id":"al1","name":"Kept"}],
            "song":[{"id":"hidden"},{"id":"seen"}]}"#),
    )
    .await;
    on(
        &server,
        "getAlbumList2",
        ok(r#""albumList2":{"album":[{"id":"al1","name":"Kept","artistId":"ar1"}]}"#),
    )
    .await;
    let source = source(&server);
    source.hide_folders(&BTreeSet::from(["2".to_owned()]));
    let starred = source.starred().await.unwrap();
    assert!(starred.found.artists.is_empty());
    let albums: Vec<_> = starred
        .found
        .albums
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(albums, ["Kept"]);
    let songs: Vec<_> = starred.found.songs.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(songs, ["seen"]);
    let asked = queries(&server, "getStarred2").await;
    assert_eq!(value(&asked[0], "musicFolderId"), Some("1"));
    // With every root hidden there is nothing to ask.
    source.hide_folders(&BTreeSet::from(["1".to_owned(), "2".to_owned()]));
    assert_eq!(source.starred().await.unwrap(), Default::default());
    assert_eq!(queries(&server, "getStarred2").await.len(), 1);
    // Starring an album forgets the albums kept, which hold its old mark.
    on(&server, "star", ok("")).await;
    let album = Target::Album(AlbumId("al1".into()));
    source.mark(&album, Change::Star(true)).await.unwrap();
}

#[tokio::test]
async fn albums_found_by_the_old_search_are_starred_as_folders() {
    let server = MockServer::start().await;
    on(&server, "search3", ResponseTemplate::new(404)).await;
    on(&server, "search", ok(r#""searchResult2":{}"#)).await;
    on(&server, "star", ok("")).await;
    let source = source(&server);
    source.search("one").await.unwrap();
    let album = Target::Album(AlbumId("d2".into()));
    source.mark(&album, Change::Star(true)).await.unwrap();
    assert_eq!(pairs(&queries(&server, "star").await[0]), [("id", "d2")]);
}

#[tokio::test]
async fn starred_directories_join_the_favorites_by_tags_once() {
    let server = MockServer::start().await;
    on(
        &server,
        "getStarred2",
        ok(r#""starred2":{"artist":[{"id":"2","name":"Ana"}],
            "album":[{"id":"al1","name":"One"}],"song":[{"id":"s1"}]}"#),
    )
    .await;
    // The album is the same one; the directory 2 is not the artist 2.
    on(
        &server,
        "getStarred",
        ok(r#""starred":{"artist":[{"id":"2","name":"Rock"}],
            "album":[{"id":"al1","title":"One","isDir":true}],"song":[{"id":"s1"}]}"#),
    )
    .await;
    let starred = source(&server).starred().await.unwrap();
    let names: Vec<_> = starred.folders.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Rock"]);
    let found = &starred.found;
    assert_eq!((found.artists.len(), found.albums.len()), (1, 1));
    assert_eq!(found.songs.len(), 1);
}
