//! What each request asks for and how answers become models, for a standard
//! server (JSON) and for airsonic-rs (XML only, several endpoints missing).
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use acli_domain::{AlbumId, AlbumOrder, ArtistId, CoverId, MusicSource, PlaylistId, SourceError};
use common::*;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn names<'a>(items: impl IntoIterator<Item = &'a String>) -> Vec<&'a str> {
    items.into_iter().map(String::as_str).collect()
}

#[tokio::test]
async fn standard_artists_and_their_albums() {
    let server = MockServer::start().await;
    on(
        &server,
        "getArtists",
        ok(r#""artists":{"index":[
            {"name":"A","artist":[{"id":"a1","name":"Ana","albumCount":2},{"name":"no id"}]},
            {"name":"B","artist":{"id":2,"albumCount":"3"}}]}"#),
    )
    .await;
    on(
        &server,
        "getArtist",
        ok(r#""artist":{"album":[
            {"id":"b1","name":"One","artist":"Ana","artistId":"a1","coverArt":"al-b1",
             "songCount":9,"duration":"61","year":1999,"genre":"Folk"},
            {"id":"b2","title":"Two","year":0,"songCount":-1,"duration":"x"},
            {"id":"b3","album":"Three"},
            {"id":"b4","name":""},
            {"name":"no id"}]}"#),
    )
    .await;
    let source = source(&server);

    let artists = source.artists().await.unwrap();
    assert_eq!(artists.len(), 2);
    assert_eq!(artists[0].id, ArtistId("a1".into()));
    assert_eq!(artists[0].name, "Ana");
    assert_eq!(artists[0].album_count, Some(2));
    assert_eq!(artists[1].id, ArtistId("2".into()));
    assert_eq!(artists[1].name, "");
    assert_eq!(artists[1].album_count, Some(3));

    let albums = source.artist_albums(&artists[0].id).await.unwrap();
    assert_eq!(
        names(albums.iter().map(|a| &a.name)),
        ["One", "Two", "Three", ""]
    );
    let one = &albums[0];
    assert_eq!(one.artist.as_deref(), Some("Ana"));
    assert_eq!(one.artist_id, Some(ArtistId("a1".into())));
    assert_eq!(one.cover, Some(CoverId("al-b1".into())));
    assert_eq!(one.song_count, Some(9));
    assert_eq!(one.duration, Some(Duration::from_secs(61)));
    assert_eq!((one.year, one.genre.as_deref()), (Some(1999), Some("Folk")));
    let two = &albums[1];
    assert_eq!((two.year, two.song_count, two.duration), (None, None, None));
    assert_eq!(
        value(&queries(&server, "getArtist").await[0], "id"),
        Some("a1")
    );
}

#[tokio::test]
async fn album_listings_send_the_order_and_cap_the_page() {
    let server = MockServer::start().await;
    on(&server, "getAlbumList2", ok(r#""albumList2":{}"#)).await;
    let source = source(&server);
    for (order, offset, size) in [
        (AlbumOrder::Newest, 0, 10),
        (AlbumOrder::Random, 20, 500),
        (AlbumOrder::ByName, 40, 9000),
    ] {
        assert!(source.albums(order, offset, size).await.unwrap().is_empty());
    }
    let sent: Vec<_> = queries(&server, "getAlbumList2")
        .await
        .iter()
        .map(|q| ["type", "offset", "size"].map(|k| value(q, k).unwrap().to_owned()))
        .collect();
    assert_eq!(
        sent,
        [
            ["newest", "0", "10"],
            ["random", "20", "500"],
            ["alphabeticalByName", "40", "500"],
        ]
    );
}

#[tokio::test]
async fn songs_playlists_and_covers_ids() {
    let server = MockServer::start().await;
    on(
        &server,
        "getAlbum",
        ok(r#""album":{"song":[
            {"id":"s1","title":"T","artist":"Ana","album":"One","albumId":"b1","coverArt":"c1",
             "track":"3","discNumber":1,"year":2001,"duration":200,"suffix":"flac",
             "bitRate":900,"surprise":{"nested":true}},
            {"id":"s2","albumId":"b1","track":0,"bitRate":99999999999},
            {"id":"s3"},
            {"id":"","title":"empty id"},
            {"title":"no id"}]}"#),
    )
    .await;
    on(
        &server,
        "getPlaylists",
        ok(r#""playlists":{"playlist":{"id":5,"name":"Road","songCount":"4"}}"#),
    )
    .await;
    on(
        &server,
        "getPlaylist",
        ok(r#""playlist":{"entry":[{"id":"s9","title":"Nine"}]}"#),
    )
    .await;
    let source = source(&server);

    let songs = source.album_songs(&AlbumId("b1".into())).await.unwrap();
    assert_eq!(songs.len(), 3);
    let s = &songs[0];
    assert_eq!((s.id.0.as_str(), s.title.as_str()), ("s1", "T"));
    assert_eq!(s.artist.as_deref(), Some("Ana"));
    assert_eq!(s.album.as_deref(), Some("One"));
    assert_eq!(s.album_id, Some(AlbumId("b1".into())));
    assert_eq!(s.cover, Some(CoverId("c1".into())));
    assert_eq!((s.track, s.disc, s.year), (Some(3), Some(1), Some(2001)));
    assert_eq!(s.duration, Some(Duration::from_secs(200)));
    assert_eq!((s.suffix.as_deref(), s.bit_rate), (Some("flac"), Some(900)));
    // With an album id and no cover there is none; without either, the song id.
    assert_eq!(
        (&songs[1].cover, songs[1].track, songs[1].bit_rate),
        (&None, None, None)
    );
    assert_eq!(songs[2].cover, Some(CoverId("s3".into())));

    let playlists = source.playlists().await.unwrap();
    assert_eq!(playlists.len(), 1);
    assert_eq!(playlists[0].id, PlaylistId("5".into()));
    assert_eq!(
        (playlists[0].name.as_str(), playlists[0].song_count),
        ("Road", Some(4))
    );
    let entries = source.playlist_songs(&playlists[0].id).await.unwrap();
    assert_eq!(names(entries.iter().map(|s| &s.title)), ["Nine"]);
    assert_eq!(
        value(&queries(&server, "getPlaylist").await[0], "id"),
        Some("5")
    );
}

#[tokio::test]
async fn standard_search_and_random_songs() {
    let server = MockServer::start().await;
    let many = |n: usize| {
        (0..n)
            .map(|i| format!(r#"{{"id":"{i}"}}"#))
            .collect::<Vec<_>>()
            .join(",")
    };
    on(
        &server,
        "search3",
        ok(&format!(
            r#""searchResult3":{{"artist":[{}],"album":[{}],"song":[{}]}}"#,
            many(25),
            many(25),
            many(60)
        )),
    )
    .await;
    on(
        &server,
        "getRandomSongs",
        ok(r#""randomSongs":{"song":[{"id":"r1"}]}"#),
    )
    .await;
    let source = source(&server);

    let found = source.search("a & b").await.unwrap();
    assert_eq!(
        (found.artists.len(), found.albums.len(), found.songs.len()),
        (20, 20, 50)
    );
    let q = &queries(&server, "search3").await[0];
    assert_eq!(value(q, "query"), Some("a & b"));
    assert_eq!(value(q, "songCount"), Some("50"));

    assert_eq!(source.random_songs(9000).await.unwrap().len(), 1);
    assert_eq!(
        value(&queries(&server, "getRandomSongs").await[0], "size"),
        Some("500")
    );
}

/// airsonic-rs redirects whatever it does not implement and answers in XML.
async fn airsonic_rs() -> MockServer {
    let server = MockServer::start().await;
    for missing in ["getArtists", "search3", "getRandomSongs"] {
        on(
            &server,
            missing,
            ResponseTemplate::new(303).insert_header("location", "/"),
        )
        .await;
    }
    on(
        &server,
        "getIndexes",
        xml("<indexes lastModified=\"1\">stray\n<index name=\"A\">text\
             <artist id=\"1\" name=\"Ana &amp; Bo &#233;\"/> more </index>\
             <index name=\"B\"><artist id=\"2\" name=\"Bea\"></artist></index></indexes>"),
    )
    .await;
    // A compilation comes once per artist row, sometimes repeated exactly.
    on(
        &server,
        "getAlbumList2",
        xml("<albumList2>\
             <album id=\"10\" name=\"Hits\" artist=\"Ana\" artistId=\"1\"/>\
             <album id=\"10\" name=\"Hits\" artist=\"Ana\" artistId=\"1\"/>\
             <album id=\"10\" name=\"Hits\" artist=\"Bea\" artistId=\"2\"/>\
             <album id=\"11\" name=\"Gone\"/>\
             <album id=\"12\" name=\"Solo\"/></albumList2>"),
    )
    .await;
    Mock::given(path("/rest/getAlbum"))
        .and(query_param("id", "10"))
        .respond_with(xml(
            "<album id=\"10\">junk<song id=\"100\" coverArt=\"\"><title>x</title></song>\
             <song id=\"101\" title=\"B\"/></album>",
        ))
        .mount(&server)
        .await;
    Mock::given(path("/rest/getAlbum"))
        .and(query_param("id", "11"))
        .respond_with(failed(70, "gone"))
        .mount(&server)
        .await;
    Mock::given(path("/rest/getAlbum"))
        .and(query_param("id", "12"))
        .respond_with(xml("<album><song id=\"120\"/><song id=\"121\"/></album>"))
        .mount(&server)
        .await;
    on(
        &server,
        "search",
        xml("<searchResult2><song id=\"100\" title=\"A\"/></searchResult2>"),
    )
    .await;
    server
}

#[tokio::test]
async fn airsonic_rs_missing_endpoints_are_replaced_and_remembered() {
    let server = airsonic_rs().await;
    let source = source(&server);

    for _ in 0..2 {
        let artists = source.artists().await.unwrap();
        assert_eq!(
            names(artists.iter().map(|a| &a.name)),
            ["Ana & Bo é", "Bea"]
        );
        assert_eq!(source.search("a").await.unwrap().songs.len(), 1);
    }
    assert_eq!(queries(&server, "getArtists").await.len(), 1);
    assert_eq!(queries(&server, "getIndexes").await.len(), 2);
    assert_eq!(queries(&server, "search3").await.len(), 1);
    let search = queries(&server, "search").await;
    assert_eq!(search.len(), 2);
    assert_eq!(value(&search[0], "count"), Some("50"));
}

#[tokio::test]
async fn airsonic_rs_albums_keep_one_row_per_artist() {
    let server = airsonic_rs().await;
    let albums = source(&server)
        .albums(AlbumOrder::Newest, 0, 10)
        .await
        .unwrap();
    let rows: Vec<_> = albums
        .iter()
        .map(|a| (a.id.0.as_str(), a.artist.as_deref()))
        .collect();
    assert_eq!(
        rows,
        [
            ("10", Some("Ana")),
            ("10", Some("Bea")),
            ("11", None),
            ("12", None)
        ]
    );
}

#[tokio::test]
async fn airsonic_rs_random_songs_come_from_whole_albums() {
    let server = airsonic_rs().await;
    let source = source(&server);

    let songs = source.random_songs(50).await.unwrap();
    let ids: Vec<_> = songs.iter().map(|s| s.id.0.as_str()).collect();
    // Album 10 is read once, the vanished 11 is skipped.
    assert_eq!(ids, ["100", "101", "120", "121"]);
    // Neither an empty coverArt nor an album id: the song id serves the cover.
    assert_eq!(songs[0].cover, Some(CoverId("100".into())));
    assert_eq!(queries(&server, "getAlbum").await.len(), 3);

    assert_eq!(source.random_songs(1).await.unwrap().len(), 1);
    assert_eq!(queries(&server, "getRandomSongs").await.len(), 1);
    // One song wanted: the first album is enough.
    assert_eq!(queries(&server, "getAlbum").await.len(), 4);
}

#[tokio::test]
async fn a_failing_album_stops_the_random_fallback() {
    let server = MockServer::start().await;
    on(&server, "getRandomSongs", ResponseTemplate::new(303)).await;
    on(
        &server,
        "getAlbumList2",
        ok(r#""albumList2":{"album":{"id":"1"}}"#),
    )
    .await;
    on(&server, "getAlbum", failed(50, "no")).await;
    let source = source(&server);
    for _ in 0..2 {
        assert!(matches!(
            source.random_songs(5).await,
            Err(SourceError::Server { code: 50, .. })
        ));
    }
    // Not remembered: the fallback never worked.
    assert_eq!(queries(&server, "getRandomSongs").await.len(), 2);
}

#[tokio::test]
async fn a_fallback_that_also_fails_is_not_remembered() {
    let server = MockServer::start().await;
    on(&server, "getArtists", ResponseTemplate::new(404)).await;
    on(&server, "getIndexes", failed(50, "no")).await;
    on(&server, "getPlaylists", failed(70, "none")).await;
    let source = source(&server);
    for _ in 0..2 {
        assert!(source.artists().await.is_err());
    }
    assert_eq!(queries(&server, "getArtists").await.len(), 2);
    assert!(matches!(
        source.playlists().await,
        Err(SourceError::NotFound)
    ));
}

#[tokio::test]
async fn xml_quirks_are_tolerated() {
    let server = MockServer::start().await;
    // Comments, CDATA, unknown entities, and an attribute named like a child.
    on(
        &server,
        "getPlaylists",
        xml("<!-- hi --><playlists playlist=\"x\">\
             <playlist id=\"1\" name=\"AB &#x21;\">&nope;<![CDATA[ignored]]></playlist></playlists>"),
    )
    .await;
    on(
        &server,
        "getPlaylist",
        body(
            "text/xml",
            "<subsonic-response status=\"ok\"><playlist><entry id=\"2\"><![CDATA[t]]>&lt;</entry>\
             </playlist></subsonic-response>",
        ),
    )
    .await;
    let source = source(&server);
    let playlists = source.playlists().await.unwrap();
    assert_eq!(names(playlists.iter().map(|p| &p.name)), ["AB !"]);
    let songs = source.playlist_songs(&playlists[0].id).await.unwrap();
    assert_eq!(songs.len(), 1);
}
