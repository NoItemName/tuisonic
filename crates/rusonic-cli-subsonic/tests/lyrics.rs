//! Lyrics and scrobbles against a fake server.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use rusonic_cli_domain::{MusicSource, Song, SongId, SourceError};
use common::{body, failed, ok, on, queries, source, value, xml};
use wiremock::{MockServer, ResponseTemplate};

fn song() -> Song {
    Song {
        id: SongId("7".into()),
        title: "Tema".into(),
        artist: Some("Banda".into()),
        album: None,
        album_id: None,
        cover: None,
        track: None,
        disc: None,
        year: None,
        duration: None,
        suffix: None,
        bit_rate: None,
        replay_gain: Default::default(),
        artist_id: None,
        mark: Default::default(),
    }
}

/// A server that declares the `songLyrics` extension, or not, once pinged.
async fn server(extension: bool) -> (MockServer, rusonic_cli_subsonic::SubsonicSource) {
    let server = MockServer::start().await;
    let ping = if extension {
        r#""version":"1.16.1","type":"x","openSubsonic":true"#
    } else {
        r#""version":"1.15.0","type":"x""#
    };
    on(&server, "ping", ok(ping)).await;
    let extensions = r#""openSubsonicExtensions":[{"name":"songLyrics","versions":[1]}]"#;
    on(&server, "getOpenSubsonicExtensions", ok(extensions)).await;
    let source = source(&server);
    source.ping().await.unwrap();
    (server, source)
}

fn times(lines: &rusonic_cli_domain::Lyrics) -> Vec<(Option<u128>, &str)> {
    lines
        .lines
        .iter()
        .map(|l| (l.at.map(|a| a.as_millis()), l.text.as_str()))
        .collect()
}

#[tokio::test]
async fn timed_lyrics_are_asked_by_id_and_preferred() {
    let (server, source) = server(true).await;
    let list = r#""lyricsList":{"structuredLyrics":[
        {"lang":"en","synced":false,"line":[{"value":"plain"}]},
        {"lang":"en","synced":true,"offset":200,
         "line":[{"start":100,"value":"one"},{"start":2500,"value":"two"}]}]}"#;
    on(&server, "getLyricsBySongId", ok(list)).await;
    let found = source.lyrics(&song()).await.unwrap().unwrap();
    assert!(found.synced);
    // The offset moves the words earlier, never before the start.
    assert_eq!(times(&found), [(Some(0), "one"), (Some(2300), "two")]);
    assert_eq!(found.line_at(Duration::from_secs(1)), Some(0));
    assert_eq!(found.line_at(Duration::from_secs(9)), Some(1));
    let asked = queries(&server, "getLyricsBySongId").await;
    assert_eq!(value(&asked[0], "id"), Some("7"));
    assert!(queries(&server, "getLyrics").await.is_empty());
}

#[tokio::test]
async fn untimed_and_disordered_lines_are_read_from_xml() {
    let (server, source) = server(true).await;
    let list = "<lyricsList><structuredLyrics synced=\"true\">\
                <line start=\"5000\">b</line><line start=\"10\">a</line>\
                </structuredLyrics></lyricsList>";
    on(&server, "getLyricsBySongId", xml(list)).await;
    let found = source.lyrics(&song()).await.unwrap().unwrap();
    assert!(!found.synced, "out of order");
    assert_eq!(found.line_at(Duration::from_secs(9)), None);
    assert_eq!(found.lines[0].text, "b");
}

#[tokio::test]
async fn without_the_extension_the_names_are_used() {
    let (server, source) = server(false).await;
    let answer = r#""lyrics":{"artist":"Banda","title":"Tema","value":"\none \n\ntwo\n"}"#;
    on(&server, "getLyrics", ok(answer)).await;
    let found = source.lyrics(&song()).await.unwrap().unwrap();
    assert_eq!(times(&found), [(None, "one"), (None, ""), (None, "two")]);
    assert!(!found.synced);
    let asked = queries(&server, "getLyrics").await;
    assert_eq!(value(&asked[0], "artist"), Some("Banda"));
    assert_eq!(value(&asked[0], "title"), Some("Tema"));
    assert!(queries(&server, "getLyricsBySongId").await.is_empty());
}

#[tokio::test]
async fn no_lyrics_and_errors_are_told_apart() {
    for answer in [
        ok(r#""lyrics":{}"#),
        xml("<lyrics artist=\"Banda\" title=\"Tema\"/>"),
        failed(70, "not found"),
        ResponseTemplate::new(404),
    ] {
        let (server, source) = server(false).await;
        on(&server, "getLyrics", answer).await;
        assert_eq!(source.lyrics(&song()).await.unwrap(), None);
    }
    let (server, source) = server(false).await;
    on(&server, "getLyrics", body("text/plain", "boom")).await;
    assert!(matches!(
        source.lyrics(&song()).await,
        Err(SourceError::Decode(_))
    ));
}

#[tokio::test]
async fn an_empty_timed_answer_falls_back_to_the_names() {
    let (server, source) = server(true).await;
    on(&server, "getLyricsBySongId", ok(r#""lyricsList":{}"#)).await;
    on(&server, "getLyrics", xml("<lyrics>uno\ndos</lyrics>")).await;
    let found = source.lyrics(&song()).await.unwrap().unwrap();
    assert_eq!(found.lines.len(), 2);
}

#[tokio::test]
async fn a_scrobble_says_whether_it_is_a_submission() {
    let server = MockServer::start().await;
    on(&server, "scrobble", ok("")).await;
    let source = source(&server);
    let id = song().id;
    source.scrobble(&id, false).await.unwrap();
    source.scrobble(&id, true).await.unwrap();
    let asked = queries(&server, "scrobble").await;
    let told: Vec<_> = asked
        .iter()
        .map(|q| (value(q, "id"), value(q, "submission")))
        .collect();
    assert_eq!(
        told,
        [(Some("7"), Some("false")), (Some("7"), Some("true"))]
    );
}
