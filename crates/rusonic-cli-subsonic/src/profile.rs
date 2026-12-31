//! Reading what a server says about itself, and how its scan goes.

use std::collections::BTreeMap;

use rusonic_cli_domain::{ScanStatus, ServerProfile, SourceError};
use serde_json::Value;

use crate::http::Http;
use crate::map::{child, list, number, string};

/// Subsonic error code: the user is not authorized for the operation.
const NOT_ALLOWED: i32 = 50;
/// The same, from servers that refuse before answering in Subsonic terms.
const HTTP_FORBIDDEN: i32 = 403;

/// A boolean, which XML sends as text.
fn flag(value: &Value, key: &str) -> bool {
    match value.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true",
        _ => false,
    }
}

/// The extensions of a `getOpenSubsonicExtensions` response.
fn extensions(response: &Value) -> BTreeMap<String, Vec<u32>> {
    list(response, "openSubsonicExtensions")
        .iter()
        .filter_map(|extension| {
            let versions = list_of_values(extension.get("versions"));
            Some((string(extension, "name")?, versions))
        })
        .collect()
}

/// Numbers in JSON; in XML, elements holding one as their text.
fn list_of_values(value: Option<&Value>) -> Vec<u32> {
    let items = match value {
        Some(Value::Array(items)) => items.as_slice(),
        Some(one) => std::slice::from_ref(one),
        None => &[],
    };
    items
        .iter()
        .filter_map(|item| {
            let found = match item {
                Value::Object(_) => number(item, "value"),
                Value::String(s) => s.parse().ok(),
                other => other.as_u64(),
            };
            u32::try_from(found?).ok()
        })
        .collect()
}

/// Completes the answer to `ping` with whatever else the server tells. Nothing
/// here can fail the start: what cannot be read is left unknown.
pub(crate) async fn read(http: &Http, ping: &Value) -> ServerProfile {
    let mut profile = ServerProfile {
        api_version: string(ping, "version"),
        server_type: string(ping, "type"),
        server_version: string(ping, "serverVersion"),
        open_subsonic: flag(ping, "openSubsonic"),
        extensions: BTreeMap::new(),
    };
    if profile.open_subsonic
        && let Ok(response) = http.get("getOpenSubsonicExtensions", &[]).await
    {
        profile.extensions = extensions(&response);
    }
    if profile.server_type.is_none()
        && let Some(version) = http.health().await
    {
        profile.server_type = Some("rusonic".to_owned());
        profile.server_version = Some(version);
    }
    profile
}

/// Tells a refusal to this user apart from other server errors.
pub(crate) fn forbidden(error: SourceError) -> SourceError {
    match error {
        SourceError::Server {
            code: NOT_ALLOWED | HTTP_FORBIDDEN,
            ..
        } => SourceError::Forbidden,
        other => other,
    }
}

/// `startScan` or `getScanStatus`.
pub(crate) async fn scan(http: &Http, endpoint: &str) -> Result<ScanStatus, SourceError> {
    let response = http.get(endpoint, &[]).await.map_err(forbidden)?;
    let status = child(&response, "scanStatus");
    Ok(ScanStatus {
        scanning: flag(status, "scanning"),
        count: number(status, "count").unwrap_or(0),
    })
}
