//! Configuration file: location, parsing, saving and server resolution.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rusonic_cli_domain::{Browse, Format, GainMode, Lang};
use serde::{Deserialize, Deserializer, Serialize};
use toml_edit::{Array, Value};

use crate::dirs;
use crate::document;
use crate::error::ConfigError;
use crate::preferences::Preferences;

const FILE_NAME: &str = "config.toml";
const ENV_URL: &str = "AIRSONIC_URL";
const ENV_USER: &str = "AIRSONIC_USER";

#[cfg(test)]
mod tests;

/// A configured Subsonic server. It never holds a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// Base URL of the server, e.g. `https://music.example.com`.
    pub url: String,
    /// Account name used to log in.
    pub username: String,
    /// Program and arguments that print the password on stdout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_command: Option<Vec<String>>,
}

/// The `[playback]` table: how songs are asked for and levelled.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Playback {
    /// `original` (the default), `opus`, `mp3` or `ogg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Highest bit rate in kbps of a transcoded stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bitrate: Option<u32>,
    /// `off` (the default), `track` or `album`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaygain: Option<String>,
    /// Tell the server what was played; off by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrobble: Option<bool>,
}

/// Contents of `config.toml`.
///
/// Unknown keys are rejected by `check_keys`. The `[state]` table is not held
/// here: it belongs to [`Preferences`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Language of the interface, `es` or `en`; absent follows the locale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// How the library is browsed at first, `tags` or `folders`; absent is tags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browse: Option<String>,
    /// The `[server]` table, if configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
    /// The `[playback]` table. Written by the user only, never saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback: Option<Playback>,
    /// The `[keys]` table: action names to the keys that replace theirs. What
    /// they mean is checked by the interface.
    #[serde(
        default,
        deserialize_with = "key_lists",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub keys: BTreeMap<String, Vec<String>>,
}

/// Each value of `[keys]` is one key or a list of them.
fn key_lists<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Keys {
        One(String),
        Many(Vec<String>),
    }
    let table = BTreeMap::<String, Keys>::deserialize(deserializer)?;
    Ok(table
        .into_iter()
        .map(|(action, keys)| match keys {
            Keys::One(key) => (action, vec![key]),
            Keys::Many(keys) => (action, keys),
        })
        .collect())
}

impl Config {
    /// The configured language, if any.
    pub fn language(&self) -> Option<Lang> {
        self.language.as_deref().and_then(Lang::parse)
    }

    /// The format to ask the server to transcode to, if any, and the highest
    /// bit rate for it.
    pub fn transcoding(&self) -> Option<(Format, Option<u32>)> {
        let playback = self.playback.as_ref()?;
        let format = Format::parse(playback.format.as_deref()?)?;
        Some((format, playback.max_bitrate))
    }

    /// The ReplayGain mode to start with: the last one chosen, else the
    /// configured one, else off.
    pub fn start_replaygain(&self, saved: &Preferences) -> GainMode {
        let named = |name: &Option<String>| name.as_deref().and_then(GainMode::parse);
        named(&saved.replaygain)
            .or_else(|| named(&self.playback.as_ref()?.replaygain))
            .unwrap_or_default()
    }

    /// Whether plays are told to the server: the switch as last set, else as
    /// configured, else not.
    pub fn start_scrobble(&self, saved: &Preferences) -> bool {
        saved
            .scrobble
            .or_else(|| self.playback.as_ref()?.scrobble)
            .unwrap_or(false)
    }

    /// The browse mode to start with: the last one chosen, else the
    /// configured one, else tags.
    pub fn start_browse(&self, saved: &Preferences) -> Browse {
        let named = |name: &Option<String>| name.as_deref().and_then(Browse::parse);
        named(&saved.browse)
            .or_else(|| named(&self.browse))
            .unwrap_or_default()
    }

    /// Path of the file: `<config dir>/rusonic-cli/config.toml` (`~/.config/...` on Linux).
    pub fn path() -> Result<PathBuf, ConfigError> {
        let dir = dirs::config_dir().ok_or(ConfigError::NoConfigDir)?;
        Ok(dir.join(FILE_NAME))
    }

    /// Loads the file; a missing file yields an empty configuration.
    pub fn load() -> Result<Self, ConfigError> {
        Self::load_from(&Self::path()?)
    }

    /// Loads the file at `path`; a missing file yields an empty configuration.
    pub(crate) fn load_from(path: &Path) -> Result<Self, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConfigError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        parse(&text, path)
    }

    /// Writes these keys atomically (temp file and rename), mode 0600 on Unix.
    /// Comments and the `[state]` table stay as they were.
    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to(&Self::path()?)
    }

    /// Writes into the file at `path`, creating its directory when needed.
    pub(crate) fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        document::update(path, |document| {
            let root = document.as_table_mut();
            let text = |value: &Option<String>| value.as_deref().map(Value::from);
            document::set(root, "language", text(&self.language));
            document::set(root, "browse", text(&self.browse));
            let Some(server) = &self.server else {
                root.remove("server");
                return;
            };
            if let Some(table) = document::table(document, "server") {
                let command = server
                    .password_command
                    .as_ref()
                    .map(|c| Value::Array(c.iter().map(String::as_str).collect::<Array>()));
                document::set(table, "url", Some(server.url.as_str().into()));
                document::set(table, "username", Some(server.username.as_str().into()));
                document::set(table, "password_command", command);
            }
        })
    }

    /// Effective server: `AIRSONIC_URL` and `AIRSONIC_USER` override the file.
    pub fn resolve_server(&self) -> Option<Server> {
        self.resolve_server_with(non_empty_env)
    }

    /// [`Config::resolve_server`] with the environment lookup injected.
    pub(crate) fn resolve_server_with(
        &self,
        env: impl Fn(&str) -> Option<String>,
    ) -> Option<Server> {
        let file = self.server.as_ref();
        let url = non_empty(env(ENV_URL))
            .or_else(|| file.map(|s| s.url.clone()))
            .filter(|s| !s.is_empty())?;
        let username = non_empty(env(ENV_USER))
            .or_else(|| file.map(|s| s.username.clone()))
            .filter(|s| !s.is_empty())?;
        Some(Server {
            url,
            username,
            password_command: file.and_then(|s| s.password_command.clone()),
        })
    }
}

/// Reads an environment variable, treating empty values as unset.
pub(crate) fn non_empty_env(key: &str) -> Option<String> {
    non_empty(env::var(key).ok())
}

/// Keeps a value only when it is not empty.
pub(crate) fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

fn parse(text: &str, path: &Path) -> Result<Config, ConfigError> {
    let parse_err = |source| ConfigError::Parse {
        path: path.to_path_buf(),
        source,
    };
    let root: toml::Value = toml::from_str(text).map_err(parse_err)?;
    if has_password(&root) {
        return Err(ConfigError::PasswordInConfig);
    }
    if let Some(table) = root.as_table() {
        check_keys(table)?;
    }
    toml::from_str(text).map_err(parse_err)
}

/// Searches every table and array for a `password` key.
fn has_password(value: &toml::Value) -> bool {
    match value {
        toml::Value::Table(table) => table
            .iter()
            .any(|(key, child)| key == "password" || has_password(child)),
        toml::Value::Array(items) => items.iter().any(has_password),
        _ => false,
    }
}

/// Rejects unknown keys, naming them (`server.foo` for nested ones).
fn check_keys(table: &toml::Table) -> Result<(), ConfigError> {
    for (key, value) in table {
        match key.as_str() {
            "server" => {
                // A value of the wrong type is left to serde, which reports it.
                let Some(server) = value.as_table() else {
                    continue;
                };
                for skey in server.keys() {
                    match skey.as_str() {
                        "url" | "username" | "password_command" => {}
                        other => return Err(ConfigError::UnknownKey(format!("server.{other}"))),
                    }
                }
            }
            "language" => {
                // A value that is not text is left to serde, which reports it.
                if let Some(code) = value.as_str()
                    && Lang::parse(code).is_none()
                {
                    return Err(ConfigError::InvalidLanguage(code.to_owned()));
                }
            }
            "browse" => {
                // A value that is not text is left to serde, which reports it.
                if let Some(name) = value.as_str()
                    && Browse::parse(name).is_none()
                {
                    return Err(ConfigError::InvalidBrowse(name.to_owned()));
                }
            }
            "playback" => {
                // A value of the wrong type is left to serde, which reports it.
                if let Some(playback) = value.as_table() {
                    check_playback(playback)?;
                }
            }
            // Written by the program and read key by key, forgiving what a
            // newer version may have left there.
            "state" => {}
            "keys" => {
                // A value that is not a table is left to serde, which reports it.
                let Some(keys) = value.as_table() else {
                    continue;
                };
                for (action, value) in keys {
                    let written = value.is_str()
                        || value
                            .as_array()
                            .is_some_and(|list| list.iter().all(toml::Value::is_str));
                    if !written {
                        return Err(ConfigError::InvalidKeys(action.clone()));
                    }
                }
            }
            other => return Err(ConfigError::UnknownKey(other.to_owned())),
        }
    }
    Ok(())
}

/// Rejects unknown keys and values of `[playback]`. Values of the wrong type
/// are left to serde.
fn check_playback(table: &toml::Table) -> Result<(), ConfigError> {
    for (key, value) in table {
        match (key.as_str(), value.as_str(), value.as_integer()) {
            ("format", Some(name), _) if name != "original" && Format::parse(name).is_none() => {
                return Err(ConfigError::InvalidFormat(name.to_owned()));
            }
            ("replaygain", Some(name), _) if GainMode::parse(name).is_none() => {
                return Err(ConfigError::InvalidReplayGain(name.to_owned()));
            }
            ("max_bitrate", _, Some(rate)) if rate <= 0 || u32::try_from(rate).is_err() => {
                return Err(ConfigError::InvalidBitRate(rate));
            }
            ("format" | "replaygain" | "max_bitrate" | "scrobble", ..) => {}
            (other, ..) => return Err(ConfigError::UnknownKey(format!("playback.{other}"))),
        }
    }
    let format = table.get("format").and_then(toml::Value::as_str);
    let limited = table
        .get("max_bitrate")
        .is_some_and(toml::Value::is_integer);
    if limited && format.is_none_or(|f| f == "original") {
        return Err(ConfigError::BitRateNeedsFormat);
    }
    Ok(())
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ConfigError> {
    let tmp = path.with_extension(format!("toml.tmp-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let result = (|| -> io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    result.map_err(|source| {
        let _ = fs::remove_file(&tmp);
        ConfigError::Io {
            path: path.to_path_buf(),
            source,
        }
    })
}
