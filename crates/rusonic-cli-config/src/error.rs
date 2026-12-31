//! Error type for configuration and credential handling.

use std::path::PathBuf;

use rusonic_cli_domain::Lang;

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
    /// The configuration file could not be edited because it is not valid TOML.
    #[error("invalid configuration in {}: {source}", .path.display())]
    Syntax {
        /// Configuration file that failed to parse.
        path: PathBuf,
        /// Underlying TOML error.
        #[source]
        source: Box<toml_edit::TomlError>,
    },
    /// The old preferences were copied, but their file could not be renamed.
    #[error(
        "the settings are now in config.toml, but {} could not be renamed: {source}",
        .path.display()
    )]
    Retire {
        /// The old preferences file.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The configuration contains a key that is not recognised.
    #[error("unknown configuration key `{0}`")]
    UnknownKey(String),
    /// The `language` key holds something else than `es` or `en`.
    #[error("unknown language `{0}`; use \"es\" or \"en\"")]
    InvalidLanguage(String),
    /// The `browse` key holds something else than `tags` or `folders`.
    #[error("unknown browse mode `{0}`; use \"tags\" or \"folders\"")]
    InvalidBrowse(String),
    /// `playback.format` holds something else than a known format.
    #[error("unknown playback format `{0}`; use \"original\", \"opus\", \"mp3\" or \"ogg\"")]
    InvalidFormat(String),
    /// `playback.replaygain` holds something else than a known mode.
    #[error("unknown ReplayGain mode `{0}`; use \"off\", \"track\" or \"album\"")]
    InvalidReplayGain(String),
    /// `playback.max_bitrate` is not a positive number.
    #[error("invalid playback.max_bitrate `{0}`; use a positive number of kbps")]
    InvalidBitRate(i64),
    /// `playback.max_bitrate` was set without a format to transcode to.
    #[error("playback.max_bitrate needs playback.format = \"opus\", \"mp3\" or \"ogg\"")]
    BitRateNeedsFormat,
    /// An action of `[keys]` holds something else than a key or a list.
    #[error("[keys]: `{0}` must be a key or a list of keys, like \"x\" or [\"x\", \"Ctrl+x\"]")]
    InvalidKeys(String),
    /// A password was written in the configuration file.
    #[error(
        "passwords must not be stored in config.toml; use one of: `rusonic-cli login` (system keyring), \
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

impl ConfigError {
    /// The message for the user in `lang`. In English it is the `Display` text.
    pub fn message(&self, lang: Lang) -> String {
        match lang {
            Lang::En => self.to_string(),
            Lang::Es => self.spanish(),
        }
    }

    fn spanish(&self) -> String {
        match self {
            Self::NoConfigDir => "no se pudo determinar la carpeta de configuración".to_owned(),
            Self::Io { path, source } => format!("error de E/S en {}: {source}", path.display()),
            Self::Parse { path, source } => {
                format!("configuración inválida en {}: {source}", path.display())
            }
            Self::Syntax { path, source } => {
                format!("configuración inválida en {}: {source}", path.display())
            }
            Self::Retire { path, source } => format!(
                "los ajustes ya están en config.toml, pero no se pudo renombrar {}: {source}",
                path.display()
            ),
            Self::UnknownKey(key) => format!("clave de configuración desconocida `{key}`"),
            Self::InvalidLanguage(code) => {
                format!("idioma desconocido `{code}`; usá \"es\" o \"en\"")
            }
            Self::InvalidBrowse(name) => {
                format!("modo de navegación desconocido `{name}`; usá \"tags\" o \"folders\"")
            }
            Self::InvalidFormat(name) => format!(
                "formato de reproducción desconocido `{name}`; usá \"original\", \"opus\", \
                 \"mp3\" u \"ogg\""
            ),
            Self::InvalidReplayGain(name) => format!(
                "modo de ReplayGain desconocido `{name}`; usá \"off\", \"track\" o \"album\""
            ),
            Self::InvalidBitRate(rate) => {
                format!("playback.max_bitrate inválido `{rate}`; usá un número positivo de kbps")
            }
            Self::BitRateNeedsFormat => {
                "playback.max_bitrate necesita playback.format = \"opus\", \"mp3\" u \"ogg\""
                    .to_owned()
            }
            Self::InvalidKeys(action) => format!(
                "[keys]: `{action}` tiene que ser una tecla o una lista de teclas, como \"x\" \
                 o [\"x\", \"Ctrl+x\"]"
            ),
            Self::PasswordInConfig => {
                "no guardes contraseñas en config.toml; usá una de estas opciones: \
                 `rusonic-cli login` (llavero del sistema), `password_command` en la tabla \
                 [server] o la variable de entorno AIRSONIC_PASSWORD"
                    .to_owned()
            }
            Self::PasswordCommandSpawn { program, source } => {
                format!("no se pudo ejecutar password_command `{program}`: {source}")
            }
            Self::PasswordCommandFailed { program, status } => {
                format!("password_command `{program}` falló ({status})")
            }
            Self::PasswordCommandOutput { program } => {
                format!("password_command `{program}` no devolvió texto UTF-8")
            }
            Self::PasswordCommandEmpty { program } => {
                format!("password_command `{program}` devolvió una contraseña vacía")
            }
            Self::Keyring(error) => format!("error del llavero: {error}"),
        }
    }
}

#[cfg(test)]
mod tests;
