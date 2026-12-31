//! Shared helpers for the wiremock tests.
#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

use rusonic_cli_subsonic::SubsonicSource;
use secrecy::SecretString;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

pub const PASSWORD: &str = "sesame &+?";

pub fn source_at(url: &str) -> SubsonicSource {
    SubsonicSource::new(url, "ana", SecretString::from(PASSWORD)).unwrap()
}

pub fn source(server: &MockServer) -> SubsonicSource {
    source_at(&server.uri())
}

/// A successful JSON envelope around `inner` (members without braces).
pub fn ok(inner: &str) -> ResponseTemplate {
    let comma = if inner.is_empty() { "" } else { "," };
    body(
        "application/json",
        format!(r#"{{"subsonic-response":{{"status":"ok"{comma}{inner}}}}}"#),
    )
}

pub fn failed(code: i32, message: &str) -> ResponseTemplate {
    body(
        "application/json",
        serde_json::json!({"subsonic-response": {
            "status": "failed",
            "error": {"code": code, "message": message}
        }})
        .to_string(),
    )
}

/// An XML envelope, as rusonic answers whatever `f` says.
pub fn xml(inner: &str) -> ResponseTemplate {
    body(
        "text/xml; charset=utf-8",
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<subsonic-response \
             xmlns=\"http://subsonic.org/restapi\" status=\"ok\" version=\"1.15.0\">{inner}\
             </subsonic-response>"
        ),
    )
}

pub fn body(content_type: &str, text: impl Into<Vec<u8>>) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(text.into(), content_type)
}

pub async fn on(server: &MockServer, endpoint: &str, response: ResponseTemplate) {
    Mock::given(path(format!("/rest/{endpoint}")))
        .respond_with(response)
        .mount(server)
        .await;
}

/// The query of every request received for `endpoint`.
pub async fn queries(server: &MockServer, endpoint: &str) -> Vec<Vec<(String, String)>> {
    let wanted = format!("/rest/{endpoint}");
    let requests = server.received_requests().await.unwrap();
    requests
        .iter()
        .filter(|r| r.url.path().ends_with(&wanted))
        .map(|r| r.url.query_pairs().into_owned().collect())
        .collect()
}

pub fn value<'a>(query: &'a [(String, String)], key: &str) -> Option<&'a str> {
    query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}
