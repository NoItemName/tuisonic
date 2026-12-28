//! Configuration file: location, parsing, saving and server resolution.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use acli_domain::Lang;
use serde::{Deserialize, Serialize};

use crate::dirs;
use crate::error::ConfigError;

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

/// Contents of `config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Language of the interface, `es` or `en`; absent follows the locale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The `[server]` table, if configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
}

impl Config {
    /// The configured language, if any.
    pub fn language(&self) -> Option<Lang> {
        self.language.as_deref().and_then(Lang::parse)
    }

    /// Path of the file: `<config dir>/airsonic-cli/config.toml` (`~/.config/...` on Linux).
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

    /// Writes the file atomically (temp file and rename), mode 0600 on Unix.
    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to(&Self::path()?)
    }

    /// Writes the file at `path`, creating its directory when needed.
    pub(crate) fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        let dir = path.parent().ok_or(ConfigError::NoConfigDir)?;
        fs::create_dir_all(dir).map_err(|source| ConfigError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let text = toml::to_string_pretty(self)?;
        write_atomic(path, text.as_bytes())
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
            other => return Err(ConfigError::UnknownKey(other.to_owned())),
        }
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
