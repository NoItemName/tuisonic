//! Hidden library roots are left out of artists, albums, search and random
//! songs, whether or not the server can do it by itself.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeSet;

use common::*;
use rusonic_cli_domain::{AlbumId, AlbumOrder, ArtistId, MusicSource, SourceError};
use rusonic_cli_subsonic::SubsonicSource;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn for_root(server: &MockServer, endpoint: &str, root: &str, response: ResponseTemplate) {
    Mock::given(path(format!("/rest/{endpoint}")))
        .and(query_param("musicFolderId", root))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn missing(server: &MockServer, endpoint: &str) {
    on(server, endpoint, ResponseTemplate::new(404)).await;
}

fn hide(source: &SubsonicSource, ids: &[&str]) {
    let ids: BTreeSet<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    source.hide_folders(&ids);
}

fn album_list(albums: &[(&str, &str, &str)]) -> ResponseTemplate {
    let albums: Vec<_> = albums
        .iter()
        .map(|(id, name, artist)| {
            format!(r#"{{"id":"{id}","name":"{name}","artist":"N{artist}","artistId":"{artist}"}}"#)
        })
        .collect();
    ok(&format!(
        r#""albumList2":{{"album":[{}]}}"#,
        albums.join(",")
    ))
}

/// Three roots: 1 and 2 have albums, 3 is the one usually hidden.
async fn library() -> MockServer {
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicFolders",
        ok(r#""musicFolders":{"musicFolder":[{"id":1},{"id":2},{"id":3}]}"#),
    )
    .await;
    for_root(
        &server,
        "getAlbumList2",
        "1",
        album_list(&[("b", "beta", "x"), ("d", "Delta", "y")]),
    )
    .await;
    for_root(
        &server,
        "getAlbumList2",
        "2",
        album_list(&[("a", "Alfa", "x"), ("c", "charlie", "z")]),
    )
    .await;
    // What the usually hidden root holds: nothing.
    for_root(&server, "getIndexes", "3", ok(r#""indexes":{}"#)).await;
    server
}

/// A server that ignores `musicFolderId` on every listing. Root 2 is hidden and
/// holds the folder `h` with `hs1` (album `mix`, shared with root 1) and, one
/// level down, `hs2` (album `secret`); `hs3` lies loose at the top.
async fn deaf() -> MockServer {
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicFolders",
        ok(r#""musicFolders":{"musicFolder":[{"id":1},{"id":2}]}"#),
    )
    .await;
    for_root(
        &server,
        "getIndexes",
        "2",
        ok(
            r#""indexes":{"index":[{"artist":[{"id":"h","name":"Hidden"}]}],
            "child":[{"id":"hs3"}]}"#,
        ),
    )
    .await;
    for (id, children) in [
        (
            "h",
            r#"{"id":"hs1","albumId":"mix"},{"id":"deep","isDir":true}"#,
        ),
        // A link back up is not followed again.
        (
            "deep",
            r#"{"id":"hs2","albumId":"secret"},{"id":"h","isDir":true}"#,
        ),
    ] {
        Mock::given(path("/rest/getMusicDirectory"))
            .and(query_param("id", id))
            .respond_with(ok(&format!(r#""directory":{{"child":[{children}]}}"#)))
            .mount(&server)
            .await;
    }
    let albums = r#"[
        {"id":"mix","name":"Mix","artist":"Nx","artistId":"x","songCount":2},
        {"id":"secret","name":"Secret","artist":"Nh","artistId":"h9","songCount":1},
        {"id":"own","name":"Own","artist":"Ny","artistId":"y","songCount":1}]"#;
    on(
        &server,
        "getAlbumList2",
        ok(&format!(r#""albumList2":{{"album":{albums}}}"#)),
    )
    .await;
    let artists = r#"[{"id":"x","name":"Nx"},{"id":"h9","name":"Nh"},{"id":"y","name":"Ny"}]"#;
    on(
        &server,
        "getArtists",
        ok(&format!(
            r#""artists":{{"index":[{{"artist":{artists}}}]}}"#
        )),
    )
    .await;
    on(
        &server,
        "getArtist",
        ok(&format!(r#""artist":{{"album":{albums}}}"#)),
    )
    .await;
    let songs = r#"[{"id":"s1","albumId":"mix"},{"id":"hs1","albumId":"mix"},
        {"id":"hs2","albumId":"secret"},{"id":"hs3"},{"id":"s2","albumId":"own"}]"#;
    on(
        &server,
        "getAlbum",
        ok(&format!(r#""album":{{"song":{songs}}}"#)),
    )
    .await;
    on(
        &server,
        "search3",
        ok(&format!(
            r#""searchResult3":{{"artist":{artists},"album":{albums},"song":{songs}}}"#
        )),
    )
    .await;
    on(
        &server,
        "getRandomSongs",
        ok(&format!(r#""randomSongs":{{"song":{songs}}}"#)),
    )
    .await;
    server
}

#[tokio::test]
async fn hidden_content_stays_out_even_if_the_server_ignores_the_root() {
    let server = deaf().await;
    let source = source(&server);
    hide(&source, &["2"]);

    let artists = source.artists().await.unwrap();
    assert_eq!(ids(artists.iter().map(|a| a.id.as_str())), "x y");
    for order in [AlbumOrder::ByName, AlbumOrder::Newest, AlbumOrder::Random] {
        let albums = source.albums(order, 0, 10).await.unwrap();
        let mut got: Vec<_> = albums.iter().map(|a| a.id.as_str()).collect();
        got.sort_unstable();
        assert_eq!(got, ["mix", "own"]);
    }
    let albums = source.artist_albums(&ArtistId("x".into())).await.unwrap();
    assert_eq!(ids(albums.iter().map(|a| a.id.as_str())), "mix own");
    let songs = source.album_songs(&AlbumId("mix".into())).await.unwrap();
    assert_eq!(ids(songs.iter().map(|s| s.id.as_str())), "s1 s2");

    let found = source.search("q").await.unwrap();
    assert_eq!(ids(found.artists.iter().map(|a| a.id.as_str())), "x y");
    assert_eq!(ids(found.albums.iter().map(|a| a.id.as_str())), "mix own");
    assert_eq!(ids(found.songs.iter().map(|s| s.id.as_str())), "s1 s2");

    let songs = source.random_songs(10).await.unwrap();
    assert_eq!(ids(songs.iter().map(|s| s.id.as_str())), "s1 s2");
    assert_eq!(source.random_songs(1).await.unwrap().len(), 1);
    // More is asked for, as part of it is thrown away.
    let asked = queries(&server, "getRandomSongs").await;
    assert_eq!(value(&asked[1], "size"), Some("500"));

    // The hidden root was walked once, until the switches change. The root
    // itself is asked for first; this server does not answer for it, so that
    // one request fails and the artist index is read instead.
    assert_eq!(queries(&server, "getMusicDirectory").await.len(), 3);
    hide(&source, &["2"]);
    source.artists().await.unwrap();
    assert_eq!(queries(&server, "getMusicDirectory").await.len(), 3);
    hide(&source, &[]);
    assert_eq!(source.artists().await.unwrap().len(), 3);
    hide(&source, &["2"]);
    source.artists().await.unwrap();
    assert_eq!(queries(&server, "getMusicDirectory").await.len(), 6);
}

#[tokio::test]
async fn a_hidden_root_that_cannot_be_walked_is_told() {
    // Without folder browsing there is no telling what is hidden.
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicFolders",
        ok(r#""musicFolders":{"musicFolder":[{"id":1},{"id":2}]}"#),
    )
    .await;
    on(
        &server,
        "getIndexes",
        ok(r#""indexes":{"index":[{"artist":[{"id":"n","name":"n"}]}]}"#),
    )
    .await;
    missing(&server, "getMusicDirectory").await;
    let source = source(&server);
    hide(&source, &["2"]);
    let unsupported = |e| matches!(e, Some(SourceError::Unsupported));
    assert!(unsupported(source.artists().await.err()));
    assert!(unsupported(
        source.albums(AlbumOrder::ByName, 0, 9).await.err()
    ));
    assert!(unsupported(source.search("q").await.err()));
    assert!(unsupported(source.random_songs(9).await.err()));
    assert!(queries(&server, "getAlbumList2").await.is_empty());
}

fn ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> String {
    ids.into_iter().collect::<Vec<_>>().join(" ")
}

#[tokio::test]
async fn artists_without_a_visible_album_are_left_out() {
    let server = library().await;
    // Airsonic ignores the root here, so it is not even sent.
    on(
        &server,
        "getArtists",
        ok(r#""artists":{"index":[{"artist":[
            {"id":"x","name":"Nx","albumCount":9},{"id":"w","name":"Nw"},
            {"id":"y","name":"Ny"},{"id":"z","name":"Nz"}]}]}"#),
    )
    .await;
    on(
        &server,
        "getArtist",
        ok(r#""artist":{"album":[{"id":"a"},{"id":"secret"},{"id":"b"}]}"#),
    )
    .await;
    let source = source(&server);
    hide(&source, &["3"]);

    let artists = source.artists().await.unwrap();
    assert_eq!(ids(artists.iter().map(|a| a.id.as_str())), "x y z");
    assert_eq!(artists[0].album_count, Some(2));

    let albums = source.artist_albums(&ArtistId("x".into())).await.unwrap();
    assert_eq!(ids(albums.iter().map(|a| a.id.as_str())), "a b");
    // One read of each visible root served both.
    assert_eq!(queries(&server, "getAlbumList2").await.len(), 2);
    assert!(
        queries(&server, "getArtists")
            .await
            .iter()
            .all(|q| value(q, "musicFolderId").is_none())
    );
}

#[tokio::test]
async fn albums_of_several_roots_are_merged_and_paged() {
    let server = library().await;
    let source = source(&server);
    hide(&source, &["3"]);

    let first = source.albums(AlbumOrder::ByName, 0, 3).await.unwrap();
    assert_eq!(ids(first.iter().map(|a| a.id.as_str())), "a b c");
    let next = source.albums(AlbumOrder::ByName, 3, 3).await.unwrap();
    assert_eq!(ids(next.iter().map(|a| a.id.as_str())), "d");
    assert_eq!(queries(&server, "getAlbumList2").await.len(), 2);

    let random = source.albums(AlbumOrder::Random, 0, 3).await.unwrap();
    assert_eq!(random.len(), 3);
    let newest = source.albums(AlbumOrder::Newest, 1, 2).await.unwrap();
    assert_eq!(ids(newest.iter().map(|a| a.id.as_str())), "a d");
}

#[tokio::test]
async fn a_single_visible_root_is_paged_by_the_server() {
    let server = library().await;
    for_root(&server, "getIndexes", "2", ok(r#""indexes":{}"#)).await;
    let source = source(&server);
    hide(&source, &["2", "3"]);
    source.albums(AlbumOrder::ByName, 100, 100).await.unwrap();
    let queries = queries(&server, "getAlbumList2").await;
    assert_eq!(queries.len(), 1);
    assert_eq!(value(&queries[0], "musicFolderId"), Some("1"));
    assert_eq!(value(&queries[0], "offset"), Some("100"));
}

#[tokio::test]
async fn a_long_root_is_read_page_by_page_until_it_repeats() {
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicFolders",
        ok(r#""musicFolders":{"musicFolder":[{"id":1},{"id":2},{"id":3}]}"#),
    )
    .await;
    let full: Vec<_> = (0..500).map(|i| format!("{i:03}")).collect();
    let full: Vec<_> = full.iter().map(|i| (i.as_str(), i.as_str(), "x")).collect();
    // The offset is ignored: the second page brings nothing new.
    for_root(&server, "getAlbumList2", "1", album_list(&full)).await;
    for_root(&server, "getAlbumList2", "2", album_list(&[])).await;
    for_root(&server, "getIndexes", "3", ok(r#""indexes":{}"#)).await;
    let source = source(&server);
    hide(&source, &["3"]);
    let albums = source.albums(AlbumOrder::ByName, 0, 500).await.unwrap();
    assert_eq!(albums.len(), 500);
    let offsets: Vec<_> = queries(&server, "getAlbumList2")
        .await
        .iter()
        .map(|q| value(q, "offset").unwrap().to_owned())
        .collect();
    assert_eq!(offsets, ["0", "500", "0"]);
}

#[tokio::test]
async fn search_and_random_songs_ask_each_visible_root() {
    let server = library().await;
    for (root, song) in [("1", "s1"), ("2", "s2")] {
        for_root(
            &server,
            "search3",
            root,
            ok(&format!(
                r#""searchResult3":{{"artist":[{{"id":"x"}}],"album":[{{"id":"al{root}"}}],
                    "song":[{{"id":"{song}"}},{{"id":"both"}}]}}"#
            )),
        )
        .await;
        for_root(
            &server,
            "getRandomSongs",
            root,
            ok(&format!(
                r#""randomSongs":{{"song":[{{"id":"{song}"}},{{"id":"both"}}]}}"#
            )),
        )
        .await;
    }
    let source = source(&server);
    hide(&source, &["3"]);

    let found = source.search("q").await.unwrap();
    assert_eq!(found.artists.len(), 1);
    assert_eq!(ids(found.albums.iter().map(|a| a.id.as_str())), "al1 al2");
    assert_eq!(ids(found.songs.iter().map(|s| s.id.as_str())), "s1 s2 both");

    let songs = source.random_songs(10).await.unwrap();
    let mut got: Vec<_> = songs.iter().map(|s| s.id.as_str()).collect();
    got.sort_unstable();
    assert_eq!(got, ["both", "s1", "s2"]);
    assert_eq!(source.random_songs(2).await.unwrap().len(), 2);
}

#[tokio::test]
async fn without_the_new_endpoints_the_old_ones_are_sifted() {
    let server = library().await;
    for endpoint in ["getArtists", "search3", "getRandomSongs"] {
        missing(&server, endpoint).await;
    }
    for (root, id, name) in [("1", "y", "Ny"), ("2", "x", "Nx")] {
        for_root(
            &server,
            "getIndexes",
            root,
            ok(&format!(
                r#""indexes":{{"index":[{{"artist":[{{"id":"{id}","name":"{name}"}}]}}]}}"#
            )),
        )
        .await;
    }
    on(
        &server,
        "search",
        ok(r#""searchResult2":{
            "artist":[{"id":"x","name":"Nx"},{"id":"w","name":"Nw"},{"id":"9","name":"Nz"}],
            "album":[{"id":"a"},{"id":"secret"}],
            "song":[{"id":"1","albumId":"a"},{"id":"2","albumId":"secret"},
                    {"id":"3","album":"beta"},{"id":"4","album":"Secret"},{"id":"5"}]}"#),
    )
    .await;
    on(&server, "getAlbum", ok(r#""album":{"song":[{"id":"r"}]}"#)).await;
    let source = source(&server);
    hide(&source, &["3"]);

    for _ in 0..2 {
        let artists = source.artists().await.unwrap();
        assert_eq!(ids(artists.iter().map(|a| a.id.as_str())), "x y");
        let found = source.search("q").await.unwrap();
        assert_eq!(ids(found.artists.iter().map(|a| a.id.as_str())), "x 9");
        assert_eq!(ids(found.albums.iter().map(|a| a.id.as_str())), "a");
        assert_eq!(ids(found.songs.iter().map(|s| s.id.as_str())), "1 3");
        // Random songs come from albums of the visible roots.
        assert!(!source.random_songs(5).await.unwrap().is_empty());
    }
    assert_eq!(queries(&server, "getArtists").await.len(), 1);
    assert_eq!(queries(&server, "search3").await.len(), 1);
    assert_eq!(queries(&server, "getRandomSongs").await.len(), 1);
}

#[tokio::test]
async fn with_every_root_hidden_there_is_nothing_to_ask_for() {
    let server = library().await;
    let source = source(&server);
    hide(&source, &["1", "2", "3"]);
    assert!(source.artists().await.unwrap().is_empty());
    let albums = source.albums(AlbumOrder::ByName, 0, 10).await.unwrap();
    assert!(albums.is_empty());
    let found = source.search("q").await.unwrap();
    assert!(found.songs.is_empty() && found.albums.is_empty());
    assert!(source.random_songs(10).await.unwrap().is_empty());
    let asked = server.received_requests().await.unwrap();
    assert!(
        asked
            .iter()
            .all(|r| r.url.path().ends_with("getMusicFolders"))
    );
}

#[tokio::test]
async fn hiding_a_root_that_is_gone_changes_nothing() {
    let server = library().await;
    on(&server, "getAlbumList2", album_list(&[])).await;
    let source = source(&server);
    hide(&source, &["gone"]);
    source.albums(AlbumOrder::Newest, 0, 10).await.unwrap();
    let queries = queries(&server, "getAlbumList2").await;
    assert_eq!(value(&queries[0], "musicFolderId"), None);
}

#[tokio::test]
async fn roots_that_cannot_be_listed() {
    // A server without roots has nothing to hide; any other failure is told,
    // so that hidden music never shows up by accident.
    let server = MockServer::start().await;
    missing(&server, "getMusicFolders").await;
    on(&server, "getAlbumList2", album_list(&[])).await;
    let without = source(&server);
    hide(&without, &["1"]);
    assert!(without.albums(AlbumOrder::ByName, 0, 1).await.is_ok());

    let server = MockServer::start().await;
    on(&server, "getMusicFolders", failed(0, "boom")).await;
    let broken = source(&server);
    hide(&broken, &["1"]);
    assert!(matches!(
        broken.random_songs(1).await,
        Err(SourceError::Server { .. })
    ));
}
