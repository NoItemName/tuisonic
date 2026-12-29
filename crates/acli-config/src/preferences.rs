//! Choices remembered between sessions, kept in the `[state]` table of
//! `config.toml`. Nothing secret goes here.

use std::fs;
use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, Value};

use crate::config::Config;
use crate::dirs;
use crate::document;
use crate::error::ConfigError;

/// The file where older versions kept these choices.
const LEGACY_FILE_NAME: &str = "preferences.toml";
const TABLE: &str = "state";

/// Contents of the `[state]` table; a missing value means the default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
    /// Last browse mode chosen, `tags` or `folders`.
    pub browse: Option<String>,
    /// Ids of the library roots left out of the library.
    pub hidden_folders: Option<Vec<String>>,
    /// Name of the colour theme; absent means `mocha`.
    pub theme: Option<String>,
    /// Last ReplayGain mode chosen, `off`, `track` or `album`.
    pub replaygain: Option<String>,
    /// Last position of the scrobbling switch.
    pub scrobble: Option<bool>,
}

impl Preferences {
    /// `<old state dir>/airsonic-cli/preferences.toml`, read from the old folder
    /// so that it is found whether or not the folder was copied already.
    fn legacy_path() -> Result<PathBuf, ConfigError> {
        let dir = dirs::legacy_state_dir().ok_or(ConfigError::NoConfigDir)?;
        Ok(dir.join(LEGACY_FILE_NAME))
    }

    /// Loads the choices; anything wrong means defaults. An old
    /// `preferences.toml` is moved into `config.toml` on the way, and the
    /// second value says why that could not be completed.
    pub fn load() -> (Self, Option<ConfigError>) {
        match Config::path() {
            Ok(config) => Self::load_from(&config, Self::legacy_path().ok().as_deref()),
            Err(_) => (Self::default(), None),
        }
    }

    /// [`Preferences::load`] from explicit paths.
    pub(crate) fn load_from(config: &Path, legacy: Option<&Path>) -> (Self, Option<ConfigError>) {
        let saved = match read_table(config).and_then(|mut root| root.remove(TABLE)) {
            Some(toml::Value::Table(state)) => state,
            _ => toml::Table::new(),
        };
        let old = legacy.and_then(|path| Some((path, read_table(path)?)));
        let Some((legacy, mut merged)) = old else {
            return (Self::from_table(&saved), None);
        };
        let previous = Self::from_table(&merged);
        // What `config.toml` already holds wins over the old file.
        merged.extend(saved);
        let moved = previous.add_to(config).and_then(|()| retire(legacy)).err();
        (Self::from_table(&merged), moved)
    }

    /// Reads each key on its own: a wrong one is ignored, not the rest.
    fn from_table(table: &toml::Table) -> Self {
        let flag = |key: &str| table.get(key).and_then(toml::Value::as_bool);
        let text = |key: &str| table.get(key)?.as_str().map(str::to_owned);
        Self {
            volume: table
                .get("volume")
                .and_then(toml::Value::as_integer)
                .and_then(|volume| u8::try_from(volume).ok()),
            shuffle: flag("shuffle"),
            repeat: text("repeat"),
            library: flag("library"),
            stage: flag("stage"),
            cover: flag("cover"),
            visualiser: text("visualiser"),
            animations: text("animations"),
            character: text("character"),
            scene: text("scene"),
            browse: text("browse"),
            hidden_folders: table
                .get("hidden_folders")
                .and_then(toml::Value::as_array)
                .and_then(|ids| {
                    ids.iter()
                        .map(|id| id.as_str().map(str::to_owned))
                        .collect()
                }),
            theme: text("theme"),
            replaygain: text("replaygain"),
            scrobble: flag("scrobble"),
        }
    }

    /// Every key of the table and the value to write under it.
    fn entries(&self) -> [(&'static str, Option<Value>); 15] {
        let flag = |value: Option<bool>| value.map(Value::from);
        let text = |value: &Option<String>| value.as_deref().map(Value::from);
        [
            ("volume", self.volume.map(|v| Value::from(i64::from(v)))),
            ("shuffle", flag(self.shuffle)),
            ("repeat", text(&self.repeat)),
            ("library", flag(self.library)),
            ("stage", flag(self.stage)),
            ("cover", flag(self.cover)),
            ("visualiser", text(&self.visualiser)),
            ("animations", text(&self.animations)),
            ("character", text(&self.character)),
            ("scene", text(&self.scene)),
            ("browse", text(&self.browse)),
            (
                "hidden_folders",
                self.hidden_folders
                    .as_ref()
                    .map(|ids| Value::Array(ids.iter().map(String::as_str).collect::<Array>())),
            ),
            ("theme", text(&self.theme)),
            ("replaygain", text(&self.replaygain)),
            ("scrobble", flag(self.scrobble)),
        ]
    }

    /// Writes into `[state]` only the keys that are not there yet.
    fn add_to(&self, path: &Path) -> Result<(), ConfigError> {
        let present = |document: &DocumentMut, key: &str| {
            document
                .get(TABLE)
                .and_then(Item::as_table_like)
                .is_some_and(|table| table.contains_key(key))
        };
        if *self == Self::default() {
            return Ok(());
        }
        document::update(path, |document| {
            for (key, value) in self.entries() {
                if value.is_some()
                    && !present(document, key)
                    && let Some(table) = document::table(document, TABLE)
                {
                    document::set(table, key, value);
                }
            }
        })
    }

    /// Writes the `[state]` table, leaving the rest of the file as it was.
    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to(&Config::path()?)
    }

    /// [`Preferences::save`] to an explicit path.
    pub(crate) fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        document::update(path, |document| {
            if *self == Self::default() && document.get(TABLE).is_none() {
                return;
            }
            if let Some(table) = document::table(document, TABLE) {
                for (key, value) in self.entries() {
                    document::set(table, key, value);
                }
            }
        })
    }
}

/// The TOML file at `path`, if it is there and can be read.
fn read_table(path: &Path) -> Option<toml::Table> {
    if !path.is_file() {
        return None;
    }
    toml::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// Renames the old file so that it is not migrated again.
fn retire(legacy: &Path) -> Result<(), ConfigError> {
    fs::rename(legacy, legacy.with_extension("toml.bak")).map_err(|source| ConfigError::Retire {
        path: legacy.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests;
