//! Choices remembered between sessions. Nothing secret goes here.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{APP_DIR, write_atomic};
use crate::error::ConfigError;

const FILE_NAME: &str = "preferences.toml";

/// Contents of `preferences.toml`; a missing value means the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// Volume in percent.
    pub volume: Option<u8>,
    /// Shuffled playback.
    pub shuffle: Option<bool>,
    /// Repeat mode name.
    pub repeat: Option<String>,
    /// Library panel visible.
    pub library: Option<bool>,
    /// Stage visible.
    pub stage: Option<bool>,
    /// Cover visible.
    pub cover: Option<bool>,
    /// Visualiser name.
    pub visualiser: Option<String>,
    /// Animation level name.
    pub animations: Option<String>,
    /// Pinned character; absent means random.
    pub character: Option<String>,
    /// Pinned scene; absent means random.
    pub scene: Option<String>,
}

impl Preferences {
    /// `<state dir>/airsonic-cli/preferences.toml`, or the local data dir where
    /// there is no state dir.
    fn path() -> Result<PathBuf, ConfigError> {
        let dirs = directories::BaseDirs::new().ok_or(ConfigError::NoConfigDir)?;
        let base = dirs.state_dir().unwrap_or_else(|| dirs.data_local_dir());
        Ok(base.join(APP_DIR).join(FILE_NAME))
    }

    /// Loads the file. Anything wrong with it means defaults.
    pub fn load() -> Self {
        Self::path().map_or_else(|_| Self::default(), |path| Self::load_from(&path))
    }

    /// [`Preferences::load`] from an explicit path.
    pub(crate) fn load_from(path: &Path) -> Self {
        if !path.is_file() {
            return Self::default();
        }
        fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the file atomically, mode 0600 on Unix.
    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to(&Self::path()?)
    }

    /// [`Preferences::save`] to an explicit path.
    pub(crate) fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        let dir = path.parent().ok_or(ConfigError::NoConfigDir)?;
        fs::create_dir_all(dir).map_err(|source| ConfigError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        write_atomic(path, toml::to_string_pretty(self)?.as_bytes())
    }
}

#[cfg(test)]
mod tests;
