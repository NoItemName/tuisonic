//! Finding the server and its password, checking them, and `login`/`logout`.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

use acli_config::{Config, ConfigError, Server};
use acli_domain::{MusicSource, SourceError};
use acli_subsonic::SubsonicSource;
use secrecy::SecretString;
use tokio::runtime::Runtime;

use crate::error::{Error, Result, bail};

/// Where the configuration and the password are kept.
pub(crate) trait Profile {
    fn load(&self) -> Result<Config, ConfigError>;
    fn save(&self, config: &Config) -> Result<(), ConfigError>;
    fn path(&self) -> Result<PathBuf, ConfigError>;
    /// The server to use, after any overrides.
    fn server(&self, config: &Config) -> Option<Server>;
    fn find_password(&self, server: &Server) -> Result<Option<SecretString>, ConfigError>;
    fn store_password(&self, server: &Server, password: &SecretString) -> Result<(), ConfigError>;
    fn forget_password(&self, server: &Server) -> Result<(), ConfigError>;
}

/// The user's files, environment and keyring.
pub(crate) struct System;

impl Profile for System {
    fn load(&self) -> Result<Config, ConfigError> {
        Config::load()
    }

    fn save(&self, config: &Config) -> Result<(), ConfigError> {
        config.save()
    }

    fn path(&self) -> Result<PathBuf, ConfigError> {
        Config::path()
    }

    fn server(&self, config: &Config) -> Option<Server> {
        config.resolve_server()
    }

    fn find_password(&self, server: &Server) -> Result<Option<SecretString>, ConfigError> {
        acli_config::find_password(server)
    }

    fn store_password(&self, server: &Server, password: &SecretString) -> Result<(), ConfigError> {
        acli_config::store_password(server, password)
    }

    fn forget_password(&self, server: &Server) -> Result<(), ConfigError> {
        acli_config::forget_password(server)
    }
}

/// Who is asked for what is missing.
pub(crate) struct Console<'a> {
    pub(crate) input: &'a mut dyn BufRead,
    pub(crate) output: &'a mut dyn Write,
    /// Shows the prompt and reads a password without echoing it.
    pub(crate) password: &'a mut dyn FnMut(&str) -> Result<SecretString>,
}

impl Console<'_> {
    fn ask(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        match default {
            Some(value) => write!(self.output, "{label} [{value}]: ")?,
            None => write!(self.output, "{label}: ")?,
        }
        self.output.flush()?;
        let mut line = String::new();
        self.input.read_line(&mut line)?;
        match (line.trim(), default) {
            ("", Some(value)) => Ok(value.to_owned()),
            ("", None) => bail!("{label}: falta el dato"),
            (value, _) => Ok(value.to_owned()),
        }
    }

    fn ask_password(&mut self, server: &Server) -> Result<SecretString> {
        (self.password)(&format!("Contraseña de {}: ", server.username))
    }
}

/// A checked connection to the configured server, asking for whatever is missing.
pub(crate) fn open(
    profile: &dyn Profile,
    console: &mut Console<'_>,
    runtime: &Runtime,
) -> Result<Arc<dyn MusicSource>> {
    let config = profile.load()?;
    let Some(server) = profile.server(&config) else {
        return login(profile, console, runtime);
    };
    let password = match profile.find_password(&server)? {
        Some(password) => password,
        None => console.ask_password(&server)?,
    };
    connect(runtime, &server, password)
}

/// Asks for the server data, checks it and saves it.
pub(crate) fn login(
    profile: &dyn Profile,
    console: &mut Console<'_>,
    runtime: &Runtime,
) -> Result<Arc<dyn MusicSource>> {
    let mut config = profile.load()?;
    let current = config.server.take();
    let url = console.ask(
        "Servidor (https://…)",
        current.as_ref().map(|s| s.url.as_str()),
    )?;
    // The address is written to the configuration file as typed.
    if holds_credentials(&url) {
        bail!("no pongas usuario ni contraseña en la dirección del servidor");
    }
    let username = console.ask("Usuario", current.as_ref().map(|s| s.username.as_str()))?;
    let password_command = current
        .filter(|s| s.url == url && s.username == username)
        .and_then(|s| s.password_command);
    let server = Server {
        url,
        username,
        password_command,
    };
    let password = console.ask_password(&server)?;
    let source = connect(runtime, &server, password.clone())?;
    writeln!(console.output, "Conectado.")?;
    if profile.store_password(&server, &password).is_err() {
        writeln!(
            console.output,
            "No hay un llavero disponible: la contraseña no se guardó y se va a pedir en cada \
             inicio.\nPara evitarlo, agregá password_command en {}",
            profile.path()?.display()
        )?;
    }
    config.server = Some(server);
    profile.save(&config)?;
    Ok(source)
}

/// Whether the address has a `user[:password]@` part.
fn holds_credentials(url: &str) -> bool {
    let rest = url.split_once("//").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.contains('@')
}

/// Removes the stored password of the configured server.
pub(crate) fn logout(profile: &dyn Profile, console: &mut Console<'_>) -> Result<()> {
    let Some(server) = profile.load()?.server else {
        bail!("no hay ningún servidor configurado");
    };
    profile.forget_password(&server)?;
    writeln!(console.output, "Contraseña olvidada.")?;
    Ok(())
}

fn connect(
    runtime: &Runtime,
    server: &Server,
    password: SecretString,
) -> Result<Arc<dyn MusicSource>> {
    let source = SubsonicSource::new(&server.url, &server.username, password)?;
    runtime
        .block_on(source.ping())
        .map_err(|error| match error {
            SourceError::Auth => Error::from("usuario o contraseña incorrectos"),
            other => format!("no se pudo conectar: {other}").into(),
        })?;
    Ok(Arc::new(source))
}

#[cfg(test)]
mod tests;
