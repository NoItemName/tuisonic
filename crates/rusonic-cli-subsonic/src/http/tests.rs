use std::net::SocketAddr;

use rusonic_cli_domain::Reason;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};

use super::*;

fn connection(base: &str) -> Http {
    Http::new(base, "ana", SecretString::from("sesame")).unwrap()
}

fn allowed(url: &str) -> bool {
    password_allowed(&Url::parse(url).unwrap())
}

#[test]
fn a_password_may_travel_over_https_or_a_private_network() {
    for url in [
        "https://music.example.com",
        "https://8.8.8.8",
        "http://localhost:4533",
        "http://LOCALHOST",
        "http://music.localhost",
        "http://127.0.0.1",
        "http://127.200.0.1",
        "http://10.0.0.1",
        "http://10.255.255.255",
        "http://172.16.0.0",
        "http://172.31.255.255",
        "http://192.168.1.10",
        "http://169.254.3.4",
        "http://2130706433",
        "http://[::1]:4533",
        "http://[fc00::1]",
        "http://[fdff::1]",
        "http://[fe80::1]",
    ] {
        assert!(allowed(url), "{url} should be allowed");
    }
}

#[test]
fn a_password_never_travels_in_clear_to_a_public_host() {
    for url in [
        "http://music.example.com",
        "http://8.8.8.8",
        "http://9.255.255.255",
        "http://11.0.0.1",
        "http://172.15.255.255",
        "http://172.32.0.1",
        "http://192.167.1.1",
        "http://192.169.0.1",
        "http://100.64.0.1",
        "http://169.253.0.1",
        "http://10.0.0.1.example.com",
        "http://192.168.1.1.nip.io",
        "http://localhost.example.com",
        "http://notlocalhost",
        "http://nas.local",
        "http://nas",
        "http://10.0.0.1@example.com",
        "http://[2001:db8::1]",
        "http://[fbff::1]",
        "http://[fec0::1]",
        "http://[::ffff:8.8.8.8]",
    ] {
        assert!(!allowed(url), "{url} should be refused");
    }
}

/// A connection to `host` whose traffic really goes to the mock server.
fn pretending(host: &str, server: &MockServer) -> Http {
    let address: SocketAddr = *server.address();
    let mut http = connection(&format!("http://{host}:{}", address.port()));
    http.client = reqwest::Client::builder()
        .no_proxy()
        .resolve(host, address)
        .build()
        .unwrap();
    http
}

#[tokio::test]
async fn error_41_on_public_plain_http_sends_no_password() {
    let server = MockServer::start().await;
    let body = r#"{"subsonic-response":{"status":"failed","error":{"code":41}}}"#;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .mount(&server)
        .await;
    let http = pretending("music.example.com", &server);

    for _ in 0..2 {
        let error = http.get("ping", &[]).await.unwrap_err();
        assert!(
            matches!(
                &error,
                SourceError::Server {
                    code: 41,
                    message: Reason::PasswordLoginNeedsHttps
                }
            ),
            "{error:?}"
        );
    }

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for request in requests {
        assert!(!request.url.query_pairs().any(|(key, _)| key == "p"));
    }
    assert!(!http.url("stream", &[]).as_str().contains("p=enc"));
}

#[tokio::test]
async fn a_silent_server_times_out_without_naming_the_address() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(20)))
        .mount(&server)
        .await;
    let mut http = connection(&server.uri());
    http.client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(30))
        .build()
        .unwrap();

    let error = http.get("ping", &[]).await.unwrap_err();

    assert!(matches!(&error, SourceError::Network(Reason::TimedOut)));
}
