//! Authentication, addresses and error mapping against a mock server.
#![allow(clippy::unwrap_used)]

mod common;

use rusonic_cli_domain::{
    AlbumId, CoverId, Directory, FolderId, Format, MusicFolderId, MusicSource, Reason, Song,
    SongId, SourceError,
};
use rusonic_cli_subsonic::{SubsonicSource, Transcoding};
use common::*;
use md5::{Digest, Md5};
use secrecy::SecretString;
use wiremock::matchers::{path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const HEX: &str = "736573616d6520262b3f";

fn md5_hex(text: &str) -> String {
    Md5::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn song(id: &str) -> Song {
    Song {
        id: SongId(id.to_owned()),
        title: String::new(),
        artist: None,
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

#[tokio::test]
async fn replay_gain_is_read_when_the_server_sends_it() {
    let server = MockServer::start().await;
    let songs = r#""album":{"song":[
        {"id":"1","replayGain":{"trackGain":-6.5,"trackPeak":0.9,"albumGain":"-7",
            "albumPeak":1.0,"fallbackGain":-3,"baseGain":0}},
        {"id":"2","replayGain":{"trackGain":"loud","albumGain":"NaN"}},
        {"id":"3"}]}"#;
    on(&server, "getAlbum", ok(songs)).await;
    let found = source(&server)
        .album_songs(&AlbumId("a".to_owned()))
        .await
        .unwrap();
    let gain = found[0].replay_gain;
    assert_eq!((gain.track_gain, gain.track_peak), (Some(-6.5), Some(0.9)));
    assert_eq!((gain.album_gain, gain.album_peak), (Some(-7.0), Some(1.0)));
    assert_eq!(gain.fallback_gain, Some(-3.0));
    assert_eq!(found[1].replay_gain, Default::default());
    assert_eq!(found[2].replay_gain, Default::default());
}

#[tokio::test]
async fn songs_are_transcoded_only_when_asked_for() {
    let server = MockServer::start().await;
    on(&server, "ping", ok("")).await;
    let of = |id: &str, suffix: &str, rate: u32| Song {
        suffix: Some(suffix.to_owned()),
        bit_rate: Some(rate),
        ..song(id)
    };
    let query = |track: &rusonic_cli_domain::Track| {
        let url = url::Url::parse(track.url.expose()).unwrap();
        url.query_pairs()
            .filter(|(k, _)| matches!(&**k, "id" | "format" | "maxBitRate"))
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&")
    };

    let plain = source(&server).track(1, &of("s", "flac", 900));
    assert_eq!(query(&plain), "id=s");
    assert_eq!(
        (plain.suffix.as_deref(), plain.transcode),
        (Some("flac"), None)
    );

    let source = source(&server).transcoding(Some(Transcoding {
        format: Format::Opus,
        max_bit_rate: Some(128),
    }));
    let track = source.track(2, &of("s", "flac", 900));
    assert_eq!(query(&track), "id=s&format=opus&maxBitRate=128");
    assert_eq!(track.suffix.as_deref(), Some("opus"));
    let transcode = track.transcode.unwrap();
    assert_eq!(
        (transcode.format, transcode.offset_param),
        (Format::Opus, None)
    );
    // Already in the format and light enough: the original.
    let kept = source.track(3, &of("o", "OPUS", 96));
    assert_eq!((query(&kept), kept.transcode), ("id=o".to_owned(), None));
    // In the format but too heavy: converted, but no offset to trust.
    let heavy = source.track(4, &of("o", "opus", 256));
    assert_eq!(query(&heavy), "id=o&format=opus&maxBitRate=128");
    assert_eq!(heavy.transcode.unwrap().offset_param, None);
}

#[tokio::test]
async fn the_offset_parameter_follows_the_server() {
    let server = MockServer::start().await;
    on(
        &server,
        "ping",
        ok(r#""openSubsonic":true,"type":"x","serverVersion":"1""#),
    )
    .await;
    on(
        &server,
        "getOpenSubsonicExtensions",
        ok(r#""openSubsonicExtensions":[{"name":"transcodeOffset","versions":[1]}]"#),
    )
    .await;
    let source = source(&server).transcoding(Some(Transcoding {
        format: Format::Mp3,
        max_bit_rate: None,
    }));
    source.ping().await.unwrap();
    let track = source.track(1, &song("s"));
    assert!(!track.url.expose().contains("maxBitRate"));
    assert_eq!(track.transcode.unwrap().offset_param, Some("timeOffset"));
}

#[tokio::test]
async fn every_request_is_signed_with_a_fresh_salt() {
    let server = MockServer::start().await;
    on(&server, "ping", ok("")).await;
    let source = source(&server);
    source.ping().await.unwrap();
    source.ping().await.unwrap();

    let queries = queries(&server, "ping").await;
    assert_eq!(queries.len(), 2);
    for q in &queries {
        let salt = value(q, "s").unwrap();
        assert!(salt.len() >= 6, "salt too short: {salt}");
        assert_eq!(
            value(q, "t").unwrap(),
            md5_hex(&format!("{PASSWORD}{salt}"))
        );
        assert_eq!(value(q, "u"), Some("ana"));
        assert_eq!(value(q, "v"), Some("1.13.0"));
        assert_eq!(value(q, "c"), Some("rusonic-cli"));
        assert_eq!(value(q, "f"), Some("json"));
        assert_eq!(value(q, "p"), None);
    }
    assert_ne!(value(&queries[0], "s"), value(&queries[1], "s"));
}

#[tokio::test]
async fn error_41_switches_to_the_password_once_and_remembers() {
    let server = MockServer::start().await;
    // Only `ping`: connecting also looks at `/health`, unsigned.
    Mock::given(path("/rest/ping"))
        .and(query_param_is_missing("p"))
        .respond_with(failed(41, "no tokens for LDAP users"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/rest/ping"))
        .and(query_param("p", format!("enc:{HEX}")))
        .and(query_param_is_missing("t"))
        .and(query_param_is_missing("s"))
        .respond_with(ok(""))
        .expect(2)
        .mount(&server)
        .await;
    let source = source(&server);
    source.ping().await.unwrap();
    source.ping().await.unwrap();

    let stream = source.stream_url(&song("1"));
    assert!(stream.expose().contains("p=enc%3A"));
    assert!(!stream.expose().contains("t="));
}

#[tokio::test]
async fn error_41_in_password_mode_is_reported_without_looping() {
    let server = MockServer::start().await;
    on(&server, "ping", failed(41, "still no")).await;
    let source = source(&server);
    let error = source.ping().await.unwrap_err();
    assert!(matches!(error, SourceError::Server { code: 41, .. }));
    assert_eq!(queries(&server, "ping").await.len(), 2);
    // Already in password mode: a single request this time.
    source.ping().await.unwrap_err();
    assert_eq!(queries(&server, "ping").await.len(), 3);
}

async fn ping_with(response: ResponseTemplate) -> Result<(), SourceError> {
    let server = MockServer::start().await;
    on(&server, "ping", response).await;
    source(&server).ping().await
}

#[tokio::test]
async fn subsonic_error_codes_map_to_errors() {
    assert!(matches!(
        ping_with(failed(40, "bad")).await,
        Err(SourceError::Auth)
    ));
    assert!(matches!(
        ping_with(failed(70, "gone")).await,
        Err(SourceError::NotFound)
    ));
    assert!(matches!(
        ping_with(failed(50, "not allowed")).await,
        Err(SourceError::Server { code: 50, message }) if message == Reason::from("not allowed")
    ));
    // A failure in XML, with the code as an attribute.
    let text =
        r#"<subsonic-response status="failed"><error code="40" message="no"/></subsonic-response>"#;
    assert!(matches!(
        ping_with(body("text/xml", text)).await,
        Err(SourceError::Auth)
    ));
    // A failure that does not say why.
    let text = r#"{"subsonic-response":{"status":"failed"}}"#;
    assert!(matches!(
        ping_with(body("application/json", text)).await,
        Err(SourceError::Server { code: 0, message }) if message == Reason::from("")
    ));
}

#[tokio::test]
async fn http_statuses_map_to_errors() {
    for status in [301, 302, 303, 307, 404, 405] {
        let result = ping_with(ResponseTemplate::new(status)).await;
        assert!(matches!(result, Err(SourceError::Unsupported)), "{status}");
    }
    for status in [400, 500, 503] {
        let result = ping_with(ResponseTemplate::new(status)).await;
        assert!(
            matches!(result, Err(SourceError::Server { code, .. }) if code == i32::from(status)),
            "{status}"
        );
        // An "ok" envelope does not make a failed status a success.
        let result = ping_with(ok("").set_body_raw(
            br#"{"subsonic-response":{"status":"ok"}}"#.to_vec(),
            "application/json",
        ))
        .await;
        assert!(result.is_ok());
        let response = ResponseTemplate::new(status).set_body_raw(
            br#"{"subsonic-response":{"status":"ok"}}"#.to_vec(),
            "application/json",
        );
        assert!(ping_with(response).await.is_err());
    }
    // The envelope still explains the failure when there is one.
    let response = ResponseTemplate::new(401).set_body_raw(
        br#"{"subsonic-response":{"status":"failed","error":{"code":40}}}"#.to_vec(),
        "application/json",
    );
    assert!(matches!(ping_with(response).await, Err(SourceError::Auth)));
}

#[tokio::test]
async fn html_error_pages_are_server_errors_not_missing_endpoints() {
    for status in [401, 500, 502, 503] {
        for content_type in ["text/html; charset=utf-8", "text/plain"] {
            let response = ResponseTemplate::new(status).set_body_raw(
                b"<!DOCTYPE html><html>Bad gateway</html>".to_vec(),
                content_type,
            );
            let result = ping_with(response).await;
            assert!(
                matches!(result, Err(SourceError::Server { code, .. }) if code == i32::from(status)),
                "{status} {content_type}: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn an_html_page_with_success_means_the_endpoint_is_missing() {
    for (content_type, text) in [
        ("text/html", "anything"),
        ("text/plain", "  <!DocType HTML><p>app</p>"),
        ("application/octet-stream", "<HTML><body/></HTML>"),
    ] {
        let result = ping_with(body(content_type, text)).await;
        assert!(matches!(result, Err(SourceError::Unsupported)), "{text}");
    }
}

#[tokio::test]
async fn unreadable_bodies_are_decode_errors() {
    for text in [
        "",
        "   ",
        "pong",
        "{\"subsonic-response\":",
        "{\"other\":{}}",
        "{\"subsonic-response\":{}}",
        "{\"subsonic-response\":{\"status\":\"maybe\"}}",
        "<subsonic-response status=\"ok\">",
        "<subsonic-response status=\"ok\"></other>",
        "<subsonic-response status=ok></subsonic-response>",
        "<subsonic-response status=\"ok\" status=\"ok\"></subsonic-response>",
        "<subsonic-response status=\"&nope;\"></subsonic-response>",
        "<?xml version=\"1.0\"?>",
    ] {
        let result = ping_with(body("application/json", text)).await;
        assert!(
            matches!(result, Err(SourceError::Decode(_))),
            "{text:?}: {result:?}"
        );
    }
    // A byte order mark and blank lines before the document are fine.
    let text = "\u{feff}\n  {\"subsonic-response\":{\"status\":\"ok\"}}";
    ping_with(body("application/json", text)).await.unwrap();
}

#[tokio::test]
async fn a_refused_connection_is_a_network_error() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let error = source_at(&format!("http://127.0.0.1:{port}"))
        .ping()
        .await
        .unwrap_err();
    assert!(matches!(
        &error,
        SourceError::Network(Reason::CouldNotConnect)
    ));
}

#[tokio::test]
async fn a_cut_answer_is_a_network_error() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream.read(&mut [0; 2048]).await.unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 500\r\n\r\n{")
            .await
            .unwrap();
    });
    let error = source_at(&url).ping().await.unwrap_err();
    server.await.unwrap();
    assert!(matches!(error, SourceError::Network(_)), "{error:?}");
}

#[test]
fn only_http_addresses_with_a_host_are_accepted() {
    for url in [
        "",
        "music.example.com",
        "ftp://music.example.com",
        "file:///etc",
        "http://",
        "localhost:4533",
    ] {
        let result = SubsonicSource::new(url, "ana", SecretString::from("sesame"));
        assert!(matches!(result, Err(SourceError::Network(_))), "{url:?}");
    }
}

#[tokio::test]
async fn path_prefix_is_kept_and_extras_in_the_address_are_dropped() {
    let server = MockServer::start().await;
    Mock::given(path("/my%20music/sub/rest/ping"))
        .respond_with(ok(""))
        .expect(3)
        .mount(&server)
        .await;
    for suffix in [
        "/my%20music/sub",
        "/my%20music/sub/",
        "/my music/sub/?old=1#top",
    ] {
        let url = format!("{}{suffix}", server.uri());
        source_at(&format!("  {url}  ")).ping().await.unwrap();
    }
    let with_userinfo = server.uri().replace("http://", "http://bob:sesame@"); // secret-scan:allow
    let stream = source_at(&with_userinfo).stream_url(&song("1"));
    assert!(!stream.expose().contains("bob"));
    assert!(!stream.expose().contains('@'));
}

#[tokio::test]
async fn awkward_ids_survive_the_round_trip() {
    let server = MockServer::start().await;
    on(&server, "getAlbum", ok(r#""album":{}"#)).await;
    let source = source(&server);
    let id = "Disco 1/a b+c&d=e#f?g%20h ñandú";
    source.album_songs(&AlbumId(id.to_owned())).await.unwrap();
    assert_eq!(
        value(&queries(&server, "getAlbum").await[0], "id"),
        Some(id)
    );

    let url = url::Url::parse(source.stream_url(&song(id)).expose()).unwrap();
    assert_eq!(url.path(), "/rest/stream");
    let got = url.query_pairs().find(|(k, _)| k == "id").unwrap().1;
    assert_eq!(got, id);
}

#[tokio::test]
async fn covers_are_images_and_errors_with_status_200_are_errors() {
    let server = MockServer::start().await;
    let png = b"\x89PNG fake".to_vec();
    Mock::given(query_param("id", "good"))
        .respond_with(body("image/png", png.clone()))
        .mount(&server)
        .await;
    Mock::given(query_param("id", "missing"))
        .respond_with(failed(70, "no cover"))
        .mount(&server)
        .await;
    Mock::given(query_param("id", "data"))
        .respond_with(ok(""))
        .mount(&server)
        .await;
    let source = source(&server);
    let cover = async |id: &str| source.cover(&CoverId(id.to_owned()), 300).await;
    assert_eq!(cover("good").await.unwrap(), png);
    assert!(matches!(cover("missing").await, Err(SourceError::NotFound)));
    assert!(matches!(cover("data").await, Err(SourceError::Decode(_))));
    let q = &queries(&server, "getCoverArt").await[0];
    assert_eq!(value(q, "size"), Some("300"));
}

#[tokio::test]
async fn an_al_cover_falls_back_to_the_bare_id() {
    let server = MockServer::start().await;
    Mock::given(query_param("id", "al-7"))
        .respond_with(failed(70, "no such cover"))
        .mount(&server)
        .await;
    Mock::given(query_param("id", "al-8"))
        .respond_with(ResponseTemplate::new(303))
        .mount(&server)
        .await;
    Mock::given(query_param("id", "al-9"))
        .respond_with(failed(50, "forbidden"))
        .mount(&server)
        .await;
    Mock::given(query_param("id", "7"))
        .respond_with(body("image/jpeg", "seven"))
        .mount(&server)
        .await;
    Mock::given(query_param("id", "8"))
        .respond_with(body("image/jpeg", "eight"))
        .mount(&server)
        .await;
    let source = source(&server);
    let cover = async |id: &str| source.cover(&CoverId(id.to_owned()), 64).await;
    assert_eq!(cover("al-7").await.unwrap(), b"seven");
    assert_eq!(cover("al-8").await.unwrap(), b"eight");
    // Other failures are not retried under another id.
    assert!(matches!(
        cover("al-9").await,
        Err(SourceError::Server { code: 50, .. })
    ));
    assert_eq!(queries(&server, "getCoverArt").await.len(), 5);
}

#[tokio::test]
async fn data_endpoints_reject_images() {
    let result = ping_with(body("image/png", "png")).await;
    assert!(matches!(result, Err(SourceError::Decode(_))));
}

/// Collects what an error or a public value can print.
fn printed(error: &SourceError) -> String {
    format!("{error}\n{error:?}\n")
}

#[tokio::test]
async fn nothing_printable_holds_a_secret() {
    let server = MockServer::start().await;
    let token_free = MockServer::start().await;
    // A server (or proxy) that echoes the whole request in its error message.
    Mock::given(path("/rest/ping"))
        .respond_with(|request: &wiremock::Request| {
            failed(0, &format!("bad request: {}", request.url))
        })
        .mount(&server)
        .await;
    Mock::given(query_param_is_missing("p"))
        .respond_with(failed(41, "no"))
        .mount(&token_free)
        .await;
    Mock::given(query_param("p", format!("enc:{HEX}")))
        .respond_with(failed(0, &format!("cannot decode enc:{HEX}")))
        .mount(&token_free)
        .await;
    on(
        &server,
        "getArtist",
        failed(10, &format!("you sent {PASSWORD}")),
    )
    .await;
    on(&server, "getAlbum", body("application/json", "{nope")).await;
    on(&server, "getPlaylists", failed(10, "ordinary message")).await;

    let source = source(&server);
    let ping = source.ping().await.unwrap_err();
    let echoed = source
        .artist_albums(&rusonic_cli_domain::ArtistId("1".into()))
        .await
        .unwrap_err();
    let broken = source.album_songs(&AlbumId("1".into())).await.unwrap_err();
    let ordinary = source.playlists().await.unwrap_err();
    let encoded = common::source(&token_free).ping().await.unwrap_err();
    let refused = source_at("http://127.0.0.1:1").ping().await.unwrap_err();
    let address = "ftp://x:sesame@h"; // secret-scan:allow
    let invalid = SubsonicSource::new(address, "ana", SecretString::from(PASSWORD))
        .err()
        .unwrap();

    let stream = source.stream_url(&song("1"));
    let mut text = [
        &ping, &echoed, &broken, &ordinary, &encoded, &refused, &invalid,
    ]
    .map(printed)
    .join("");
    text.push_str(&format!("{stream:?} {:?}", song("1")));

    let mut secrets = vec![
        PASSWORD.to_owned(),
        "sesame".to_owned(),
        HEX.to_owned(),
        stream.expose().to_owned(),
        "://".to_owned(),
    ];
    for q in queries(&server, "ping").await {
        secrets.push(value(&q, "t").unwrap().to_owned());
        secrets.push(value(&q, "s").unwrap().to_owned());
    }
    for secret in secrets {
        assert!(!text.contains(&secret), "{secret} leaked in:\n{text}");
    }
    // Harmless messages are still shown.
    assert!(text.contains("ordinary message"));
}

#[tokio::test]
async fn music_folders_are_listed() {
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicFolders",
        ok(r#""musicFolders":{"musicFolder":[{"id":0,"name":"Music"},{"id":1,"name":"Live"}]}"#),
    )
    .await;
    let folders = source(&server).music_folders().await.unwrap();
    let found: Vec<_> = folders
        .iter()
        .map(|f| (f.id.as_str(), f.name.as_str()))
        .collect();
    assert_eq!(found, [("0", "Music"), ("1", "Live")]);
}

#[tokio::test]
async fn the_folder_index_joins_the_letters_and_keeps_loose_songs() {
    let server = MockServer::start().await;
    on(
        &server,
        "getIndexes",
        ok(r#""indexes":{"index":[
            {"name":"A","artist":[{"id":"10","name":"Air"}]},
            {"name":"B","artist":{"id":"11","name":"Beck"}}],
            "child":[{"id":"9","isDir":false,"title":"Loose"}]}"#),
    )
    .await;
    let source = source(&server);
    let root = MusicFolderId("1".to_owned());
    let index = source.folder_index(Some(&root)).await.unwrap();
    assert_eq!(index.folders.len(), 2);
    assert_eq!(index.folders[1].id.as_str(), "11");
    assert_eq!(index.folders[1].name, "Beck");
    assert_eq!(index.songs[0].title, "Loose");
    source.folder_index(None).await.unwrap();

    let queries = queries(&server, "getIndexes").await;
    assert_eq!(value(&queries[0], "musicFolderId"), Some("1"));
    assert_eq!(value(&queries[1], "musicFolderId"), None);
}

#[tokio::test]
async fn a_directory_is_split_into_folders_and_songs() {
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicDirectory",
        ok(r#""directory":{"id":"10","name":"Air","child":[
            {"id":"20","isDir":true,"title":"Moon Safari","artist":"Air","coverArt":"c20"},
            {"id":"21","isDir":false,"title":"Extra","track":1,"duration":60}]}"#),
    )
    .await;
    let id = FolderId("10".to_owned());
    let found = source(&server).directory(&id).await.unwrap();
    assert_eq!(found.folders.len(), 1);
    assert_eq!(found.folders[0].name, "Moon Safari");
    assert_eq!(found.folders[0].artist.as_deref(), Some("Air"));
    assert_eq!(found.folders[0].cover, Some(CoverId("c20".to_owned())));
    assert_eq!(found.songs.len(), 1);
    assert_eq!(found.songs[0].title, "Extra");
    assert_eq!(found.songs[0].track, Some(1));
    let queries = queries(&server, "getMusicDirectory").await;
    assert_eq!(value(&queries[0], "id"), Some("10"));
}

#[tokio::test]
async fn a_directory_in_xml_tells_folders_by_their_text_flag() {
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicDirectory",
        xml(
            "<directory id=\"1\"><child id=\"2\" isDir=\"true\" title=\"Disc\"/>\
             <child id=\"3\" isDir=\"false\" title=\"Song\"/></directory>",
        ),
    )
    .await;
    let id = FolderId("1".to_owned());
    let found = source(&server).directory(&id).await.unwrap();
    assert_eq!(found.folders[0].name, "Disc");
    assert_eq!(found.songs[0].title, "Song");
}

#[tokio::test]
async fn an_empty_folder_has_nothing_in_it() {
    let server = MockServer::start().await;
    on(
        &server,
        "getMusicDirectory",
        ok(r#""directory":{"id":"1","name":"Empty"}"#),
    )
    .await;
    let id = FolderId("1".to_owned());
    let found = source(&server).directory(&id).await.unwrap();
    assert_eq!(found, Directory::default());
}

#[tokio::test]
async fn a_server_without_folder_browsing_says_it_is_unsupported() {
    let server = MockServer::start().await;
    on(&server, "getMusicFolders", ResponseTemplate::new(404)).await;
    assert!(matches!(
        source(&server).music_folders().await,
        Err(SourceError::Unsupported)
    ));
}
