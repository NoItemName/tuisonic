//! Configuration: TOML files, platform paths and credentials.

mod config;
mod dirs;
mod error;
mod password;
mod preferences;

pub use config::{Config, Server};
pub use dirs::data_dir;
pub use error::ConfigError;
pub use password::{find_password, forget_password, store_password};
pub use preferences::Preferences;
