//! Error type for configuration and credential handling.

use std::path::PathBuf;

/// Errors from reading, writing or resolving configuration and passwords.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The user's configuration directory cannot be determined.
    #[error("could not determine the configuration directory")]
    NoConfigDir,
    /// A file or directory could not be read or written.
    #[error("I/O error on {}: {source}", .path.display())]
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The configuration file is not valid TOML for this schema.
    #[error("invalid configuration in {}: {source}", .path.display())]
    Parse {
        /// Configuration file that failed to parse.
        path: PathBuf,
        /// Underlying TOML error.
        #[source]
        source: toml::de::Error,
    },
    /// The configuration could not be serialized.
    #[error("could not serialize configuration: {0}")]
    Serialize(#[from] toml::ser::Error),
    /// The configuration contains a key that is not recognised.
    #[error("unknown configuration key `{0}`")]
    UnknownKey(String),
    /// The `language` key holds something else than `es` or `en`.
    #[error("unknown language `{0}`; use \"es\" or \"en\"")]
    InvalidLanguage(String),
    /// A password was written in the configuration file.
    #[error(
        "passwords must not be stored in config.toml; use one of: `airsonic-cli login` (system keyring), \
         `password_command` in the [server] table, or the AIRSONIC_PASSWORD environment variable"
    )]
    PasswordInConfig,
    /// The `password_command` program could not be started.
    #[error("could not run password_command `{program}`: {source}")]
    PasswordCommandSpawn {
        /// Program that failed to start.
        program: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The `password_command` program exited unsuccessfully (its output is not shown).
    #[error("password_command `{program}` failed ({status})")]
    PasswordCommandFailed {
        /// Program that failed.
        program: String,
        /// Exit status as text.
        status: String,
    },
    /// The `password_command` output is not UTF-8 text.
    #[error("password_command `{program}` did not print UTF-8 text")]
    PasswordCommandOutput {
        /// Program whose output was rejected.
        program: String,
    },
    /// The `password_command` printed nothing.
    #[error("password_command `{program}` printed an empty password")]
    PasswordCommandEmpty {
        /// Program that printed nothing.
        program: String,
    },
    /// The system keyring reported an error.
    #[error("keyring error: {0}")]
    Keyring(#[from] keyring::Error),
}
