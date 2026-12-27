//! Configuration: TOML files, platform paths and credentials.

mod config;
mod error;

pub use config::{Config, Server};
pub use error::ConfigError;
