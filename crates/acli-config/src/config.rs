//! Configuration file: location, parsing, saving and server resolution.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::ConfigError;

pub(crate) const APP_DIR: &str = "airsonic-cli";
const FILE_NAME: &str = "config.toml";
const ENV_URL: &str = "AIRSONIC_URL";
const ENV_USER: &str = "AIRSONIC_USER";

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
    /// The `[server]` table, if configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
}

impl Config {
    /// Path of the file: `<config dir>/airsonic-cli/config.toml` (`~/.config/...` on Linux).
    pub fn path() -> Result<PathBuf, ConfigError> {
        let dirs = directories::BaseDirs::new().ok_or(ConfigError::NoConfigDir)?;
        Ok(dirs.config_dir().join(APP_DIR).join(FILE_NAME))
    }

    /// Loads the file; a missing file yields an empty configuration.
    pub fn load() -> Result<Self, ConfigError> {
        let path = Self::path()?;
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(ConfigError::Io { path, source }),
        };
        parse(&text, &path)
    }

    /// Writes the file atomically (temp file and rename), mode 0600 on Unix.
    pub fn save(&self) -> Result<(), ConfigError> {
        let path = Self::path()?;
        let dir = path.parent().ok_or(ConfigError::NoConfigDir)?;
        fs::create_dir_all(dir).map_err(|source| ConfigError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let text = toml::to_string_pretty(self)?;
        write_atomic(&path, text.as_bytes())
    }

    /// Effective server: `AIRSONIC_URL` and `AIRSONIC_USER` override the file.
    pub fn resolve_server(&self) -> Option<Server> {
        let file = self.server.as_ref();
        let url = non_empty_env(ENV_URL)
            .or_else(|| file.map(|s| s.url.clone()))
            .filter(|s| !s.is_empty())?;
        let username = non_empty_env(ENV_USER)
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
    env::var(key).ok().filter(|v| !v.is_empty())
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
                let server = value
                    .as_table()
                    .ok_or_else(|| ConfigError::UnknownKey(key.clone()))?;
                for skey in server.keys() {
                    match skey.as_str() {
                        "url" | "username" | "password_command" => {}
                        other => return Err(ConfigError::UnknownKey(format!("server.{other}"))),
                    }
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
