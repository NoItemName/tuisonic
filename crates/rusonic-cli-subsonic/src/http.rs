//! Requests, authentication and response handling.

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use md5::{Digest, Md5};
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use rusonic_cli_domain::{Reason, SourceError};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use url::{Host, Url};

use crate::decode;

const API_VERSION: &str = "1.13.0";
const CLIENT_NAME: &str = "rusonic-cli";
/// The optional `/health` probe must not hold up the start.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(1);
/// Subsonic error code: token authentication is not supported for this user.
const TOKEN_UNSUPPORTED: i32 = 41;

/// A successful response.
pub(crate) enum Body {
    /// Image bytes.
    Image(Vec<u8>),
    /// Content of the `subsonic-response` element.
    Data(Value),
}

/// An authenticated connection to one server. No `Debug`: it holds the password.
pub(crate) struct Http {
    client: reqwest::Client,
    base: Url,
    username: String,
    password: SecretString,
    password_mode: AtomicBool,
}

impl Http {
    pub(crate) fn new(
        base_url: &str,
        username: &str,
        password: SecretString,
    ) -> Result<Self, SourceError> {
        let invalid = || SourceError::Network(Reason::InvalidAddress);
        let mut base = Url::parse(base_url.trim()).map_err(|_| invalid())?;
        if !matches!(base.scheme(), "http" | "https") || base.host().is_none() {
            return Err(invalid());
        }
        base.set_query(None);
        base.set_fragment(None);
        base.set_username("").map_err(|()| invalid())?;
        base.set_password(None).map_err(|()| invalid())?;
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(network)?;
        Ok(Self {
            client,
            base,
            username: username.to_owned(),
            password,
            password_mode: AtomicBool::new(false),
        })
    }

    /// The signed URL of an endpoint in the given authentication mode.
    fn signed(&self, endpoint: &str, params: &[(&str, &str)], password_mode: bool) -> Url {
        let mut url = self.base.clone();
        let prefix = self.base.path().trim_end_matches('/');
        url.set_path(&format!("{prefix}/rest/{endpoint}"));
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("u", &self.username);
            let password = self.password.expose_secret();
            if password_mode {
                query.append_pair("p", &format!("enc:{}", hex(password.as_bytes())));
            } else {
                let salt = format!("{:016x}", rand::random::<u64>());
                let token = Md5::digest(format!("{password}{salt}").as_bytes());
                query.append_pair("t", &hex(&token));
                query.append_pair("s", &salt);
            }
            query.append_pair("v", API_VERSION);
            query.append_pair("c", CLIENT_NAME);
            query.extend_pairs(params);
        }
        url
    }

    /// The signed URL of an endpoint in the active authentication mode.
    pub(crate) fn url(&self, endpoint: &str, params: &[(&str, &str)]) -> Url {
        self.signed(endpoint, params, self.password_mode.load(Ordering::Relaxed))
    }

    /// Who the requests are signed as.
    pub(crate) fn username(&self) -> &str {
        &self.username
    }

    /// How long the address of a `GET` with these parameters would be.
    pub(crate) fn length(&self, endpoint: &str, params: &[(&str, &str)]) -> usize {
        self.url(endpoint, params).as_str().len() + "&f=json".len()
    }

    /// Sends every parameter as a form, for requests too long for an address.
    /// None stays in the address: a server that does not read forms then
    /// refuses the request instead of acting on half of it.
    pub(crate) async fn post(
        &self,
        endpoint: &str,
        params: &[(&str, &str)],
    ) -> Result<Value, SourceError> {
        // With the suffix: Airsonic refuses other forms as forged requests.
        let mut url = self.url(&format!("{endpoint}.view"), params);
        url.query_pairs_mut().append_pair("f", "json");
        let secrets = self.secrets(&url);
        let form = url.query().unwrap_or_default().to_owned();
        url.set_query(None);
        let request = self
            .client
            .post(url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form);
        let response = request.send().await.map_err(network)?;
        match answer(response, &secrets).await? {
            Body::Data(value) => Ok(value),
            Body::Image(_) => Err(SourceError::Decode(Reason::UnexpectedImage)),
        }
    }

    async fn send(
        &self,
        endpoint: &str,
        params: &[(&str, &str)],
        password_mode: bool,
    ) -> Result<Body, SourceError> {
        let mut url = self.signed(endpoint, params, password_mode);
        url.query_pairs_mut().append_pair("f", "json");
        let secrets = self.secrets(&url);
        let response = self.client.get(url).send().await.map_err(network)?;
        answer(response, &secrets).await
    }

    /// The version `/health` reports, an endpoint of rusonic alone. It is
    /// asked without credentials and briefly, and any surprise means no.
    pub(crate) async fn health(&self) -> Option<String> {
        let mut url = self.base.clone();
        let prefix = self.base.path().trim_end_matches('/');
        url.set_path(&format!("{prefix}/health"));
        let request = self.client.get(url).timeout(HEALTH_TIMEOUT);
        let response = request.send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let body: Value = serde_json::from_slice(&response.bytes().await.ok()?).ok()?;
        (body.get("status")?.as_str()? == "ok")
            .then(|| body.get("version")?.as_str().map(str::to_owned))?
    }

    /// Everything a server message must not repeat.
    fn secrets(&self, url: &Url) -> Vec<String> {
        let password = self.password.expose_secret();
        let mut secrets = vec!["://".to_owned()];
        if !password.is_empty() {
            secrets.push(password.to_owned());
            secrets.push(hex(password.as_bytes()));
        }
        secrets.extend(
            url.query_pairs()
                .filter(|(key, _)| key == "t" || key == "s")
                .map(|(_, value)| value.into_owned()),
        );
        secrets
    }

    /// Performs a request, switching to password authentication if the server asks for it.
    pub(crate) async fn fetch(
        &self,
        endpoint: &str,
        params: &[(&str, &str)],
    ) -> Result<Body, SourceError> {
        let password_mode = self.password_mode.load(Ordering::Relaxed);
        match self.send(endpoint, params, password_mode).await {
            Err(SourceError::Server {
                code: TOKEN_UNSUPPORTED,
                ..
            }) if !password_mode => {
                if !password_allowed(&self.base) {
                    return Err(SourceError::Server {
                        code: TOKEN_UNSUPPORTED,
                        message: Reason::PasswordLoginNeedsHttps,
                    });
                }
                self.password_mode.store(true, Ordering::Relaxed);
                self.send(endpoint, params, true).await
            }
            result => result,
        }
    }

    /// Performs a request that returns data.
    pub(crate) async fn get(
        &self,
        endpoint: &str,
        params: &[(&str, &str)],
    ) -> Result<Value, SourceError> {
        match self.fetch(endpoint, params).await? {
            Body::Data(value) => Ok(value),
            Body::Image(_) => Err(SourceError::Decode(Reason::UnexpectedImage)),
        }
    }
}

/// What a response holds, or why it is not a good one.
async fn answer(response: reqwest::Response, secrets: &[String]) -> Result<Body, SourceError> {
    let status = response.status();
    if status.is_redirection() || matches!(status.as_u16(), 404 | 405) {
        return Err(SourceError::Unsupported);
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let bytes = response.bytes().await.map_err(network)?;
    let failed = || SourceError::Server {
        code: i32::from(status.as_u16()),
        message: Reason::HttpError,
    };
    // An HTML page with success is the web app answering for an unknown
    // endpoint; with a failure status it is just an error page.
    if content_type.starts_with("text/html") {
        return Err(if status.is_success() {
            SourceError::Unsupported
        } else {
            failed()
        });
    }
    if status.is_success() && content_type.starts_with("image/") {
        return Ok(Body::Image(bytes.to_vec()));
    }
    match decode::envelope(&bytes) {
        Ok(_) | Err(SourceError::Decode(_) | SourceError::Unsupported) if !status.is_success() => {
            Err(failed())
        }
        result => result
            .map(Body::Data)
            .map_err(|error| withhold(error, secrets)),
    }
}

/// Whether sending the password itself is acceptable to this address.
fn password_allowed(base: &Url) -> bool {
    if base.scheme() == "https" {
        return true;
    }
    match base.host() {
        Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(Host::Ipv4(ip)) => is_local(IpAddr::V4(ip)),
        Some(Host::Ipv6(ip)) => is_local(IpAddr::V6(ip)),
        None => false,
    }
}

fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Server messages are shown to the user, and some echo the request.
fn withhold(error: SourceError, secrets: &[String]) -> SourceError {
    match error {
        SourceError::Server { code, message }
            if secrets
                .iter()
                .any(|secret| message.to_string().contains(secret)) =>
        {
            SourceError::Server {
                code,
                message: Reason::MessageWithheld,
            }
        }
        other => other,
    }
}

/// A transport error without its URL, which would carry the credentials.
fn network(error: reqwest::Error) -> SourceError {
    let error = error.without_url();
    let message = if error.is_timeout() {
        Reason::TimedOut
    } else if error.is_connect() {
        Reason::CouldNotConnect
    } else {
        Reason::Other(error.to_string())
    };
    SourceError::Network(message)
}

#[cfg(test)]
mod tests;
