//! Configuration: TOML files, platform paths and credentials.

mod config;
mod dirs;
mod document;
mod error;
mod password;
mod preferences;
mod themes;

pub use config::{Config, Playback, Server};
pub use dirs::{data_dir, migrate_legacy_dirs, state_dir};
pub use error::ConfigError;
pub use password::{find_password, forget_password, store_password};
pub use preferences::Preferences;
pub use themes::{ThemeError, load_themes};
