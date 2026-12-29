//! What is learnt on connecting, and the library scan, against fake servers.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use acli_domain::{MusicSource, ScanStatus, ServerProfile, SourceError};
use common::{body, failed, ok, on, source, source_at, xml};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn requests(server: &MockServer) -> Vec<String> {
    let received = server.received_requests().await.unwrap();
    received.iter().map(|r| r.url.path().to_owned()).collect()
}

async fn connected(server: &MockServer) -> ServerProfile {
    let source = source(server);
    assert_eq!(source.profile(), ServerProfile::default());
    source.ping().await.unwrap();
    source.profile()
}

#[tokio::test]
async fn an_open_subsonic_server_lists_its_extensions() {
    let server = MockServer::start().await;
    let ping =
        r#""version":"1.16.1","type":"navidrome","serverVersion":"0.53","openSubsonic":true"#;
    on(&server, "ping", ok(ping)).await;
    let list = r#""openSubsonicExtensions":[{"name":"transcodeOffset","versions":[1]},
        {"name":"songLyrics","versions":[1,2]},{"versions":[1]}]"#;
    on(&server, "getOpenSubsonicExtensions", ok(list)).await;

    let profile = connected(&server).await;
    assert_eq!(profile.api_version.as_deref(), Some("1.16.1"));
    assert_eq!(profile.server_type.as_deref(), Some("navidrome"));
    assert_eq!(profile.server_version.as_deref(), Some("0.53"));
    assert!(profile.open_subsonic);
    assert_eq!(profile.extensions.len(), 2);
    assert_eq!(profile.extensions["songLyrics"], [1, 2]);
    assert!(profile.synced_lyrics());
    assert_eq!(profile.transcode_offset_param(), Some("timeOffset"));
    // It said what it is: `/health` is not asked for.
    assert!(!requests(&server).await.contains(&"/health".to_owned()));
}

#[tokio::test]
async fn extensions_are_read_from_xml_too() {
    let server = MockServer::start().await;
    let ping = body(
        "text/xml",
        r#"<subsonic-response status="ok" version="1.16.1" type="other" openSubsonic="true"/>"#,
    );
    on(&server, "ping", ping).await;
    let list = xml(
        r#"<openSubsonicExtensions name="songLyrics"><versions>1</versions>
           </openSubsonicExtensions>"#,
    );
    on(&server, "getOpenSubsonicExtensions", list).await;

    let profile = connected(&server).await;
    assert!(profile.open_subsonic);
    assert_eq!(profile.extensions["songLyrics"], [1]);
}

#[tokio::test]
async fn a_server_that_says_nothing_still_connects() {
    let server = MockServer::start().await;
    on(&server, "ping", ok("")).await;

    let profile = connected(&server).await;
    assert_eq!(profile, ServerProfile::default());
    // Given the benefit of the doubt, and nothing extra assumed.
    assert!(profile.favorites() && profile.scrobble() && profile.play_queue());
    assert!(!profile.synced_lyrics());
    assert_eq!(profile.transcode_offset_param(), None);
    assert_eq!(requests(&server).await, ["/rest/ping", "/health"]);
}

#[tokio::test]
async fn failing_extensions_do_not_stop_the_start() {
    let server = MockServer::start().await;
    on(&server, "ping", ok(r#""type":"x","openSubsonic":true"#)).await;
    on(&server, "getOpenSubsonicExtensions", failed(0, "no")).await;

    let profile = connected(&server).await;
    assert!(profile.open_subsonic);
    assert!(profile.extensions.is_empty());
}

#[tokio::test]
async fn health_recognises_airsonic_rs() {
    let server = MockServer::start().await;
    on(&server, "ping", xml("")).await;
    let health = body("application/json", r#"{"status":"ok","version":"0.3.0"}"#);
    Mock::given(path("/music/health"))
        .respond_with(health)
        .mount(&server)
        .await;
    Mock::given(path("/music/rest/ping"))
        .respond_with(xml(""))
        .mount(&server)
        .await;

    let source = source_at(&format!("{}/music/", server.uri()));
    source.ping().await.unwrap();
    let profile = source.profile();
    assert_eq!(profile.server_type.as_deref(), Some("airsonic-rs"));
    assert_eq!(profile.server_version.as_deref(), Some("0.3.0"));
    assert_eq!(profile.transcode_offset_param(), Some("offsetSeconds"));
    // Asked without credentials.
    let received = server.received_requests().await.unwrap();
    let probe = received.iter().find(|r| r.url.path() == "/music/health");
    assert_eq!(probe.unwrap().url.query(), None);
}

#[tokio::test]
async fn anything_else_at_health_is_ignored() {
    let surprises = [
        ResponseTemplate::new(500),
        body("text/html", "<html></html>"),
        body("application/json", r#"{"status":"down","version":"1"}"#),
        body("application/json", r#"{"status":"ok"}"#),
        body("application/json", r#"{"version":"1"}"#),
    ];
    for surprise in surprises {
        let server = MockServer::start().await;
        on(&server, "ping", ok("")).await;
        Mock::given(path("/health"))
            .respond_with(surprise)
            .mount(&server)
            .await;
        assert_eq!(connected(&server).await.server_type, None);
    }
}

#[tokio::test]
async fn a_silent_health_barely_delays() {
    let server = MockServer::start().await;
    on(&server, "ping", ok("")).await;
    Mock::given(path("/health"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(30)))
        .mount(&server)
        .await;
    let started = Instant::now();
    assert_eq!(connected(&server).await.server_type, None);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn a_scan_is_started_and_followed() {
    let server = MockServer::start().await;
    let running = r#""scanStatus":{"scanning":true,"count":7}"#;
    on(&server, "startScan", ok(running)).await;
    on(
        &server,
        "getScanStatus",
        xml(r#"<scanStatus scanning="false" count="42"/>"#),
    )
    .await;
    let source = source(&server);
    let status = |scanning, count| ScanStatus { scanning, count };
    assert_eq!(source.start_scan().await.unwrap(), status(true, 7));
    assert_eq!(source.scan_status().await.unwrap(), status(false, 42));
}

#[tokio::test]
async fn a_scan_may_be_refused_or_missing() {
    let refusals = [
        failed(50, "User is not authorized"),
        ResponseTemplate::new(403).set_body_raw("<html></html>", "text/html"),
        ResponseTemplate::new(403).set_body_raw(r#"{"status":403}"#, "application/json"),
    ];
    for refusal in refusals {
        let server = MockServer::start().await;
        on(&server, "startScan", refusal).await;
        let error = source(&server).start_scan().await.unwrap_err();
        assert!(matches!(error, SourceError::Forbidden), "{error:?}");
    }
    let server = MockServer::start().await;
    let source = source(&server);
    let error = source.start_scan().await.unwrap_err();
    assert!(matches!(error, SourceError::Unsupported), "{error:?}");
    on(&server, "getScanStatus", failed(0, "internal error")).await;
    let error = source.scan_status().await.unwrap_err();
    assert!(
        matches!(error, SourceError::Server { code: 0, .. }),
        "{error:?}"
    );
}
