//! Finding the server and its password, checking them, and `login`/`logout`.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use secrecy::SecretString;
use tokio::runtime::Runtime;
use tuisonic_config::{Config, ConfigError, Server};
use tuisonic_domain::{
    Lang, MusicSource, Reason, SourceError, Text, could_not_connect, missing_value, no_keyring,
    password_prompt,
};
use tuisonic_subsonic::{SubsonicSource, Transcoding};
use tuisonic_tui::{Attempt, Credentials, Field, Prompt, Refusal};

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
        tuisonic_config::find_password(server)
    }

    fn store_password(&self, server: &Server, password: &SecretString) -> Result<(), ConfigError> {
        tuisonic_config::store_password(server, password)
    }

    fn forget_password(&self, server: &Server) -> Result<(), ConfigError> {
        tuisonic_config::forget_password(server)
    }
}

/// The language to use: the one asked for, else the configured one, else the
/// one of the locale, read through `env`.
pub(crate) fn language(
    flag: Option<Lang>,
    config: Option<Lang>,
    env: impl Fn(&str) -> Option<String>,
) -> Lang {
    flag.or(config).unwrap_or_else(|| {
        let [lc_all, lc_messages, lang] = ["LC_ALL", "LC_MESSAGES", "LANG"].map(env);
        Lang::detect(lc_all.as_deref(), lc_messages.as_deref(), lang.as_deref())
    })
}

/// Who is asked for what is missing.
pub(crate) struct Console<'a> {
    pub(crate) lang: Lang,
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
            ("", None) => bail!("{}", missing_value(self.lang, label)),
            (value, _) => Ok(value.to_owned()),
        }
    }

    fn ask_password(&mut self, server: &Server) -> Result<SecretString> {
        (self.password)(&password_prompt(self.lang, &server.username))
    }
}

/// What opening the interface starts from.
pub(crate) enum Opening {
    /// A checked connection.
    Ready(Arc<dyn MusicSource>),
    /// The login view has to ask first.
    Ask(Prompt),
}

/// How long the password may take before saying what it waits for.
const PATIENCE: Duration = Duration::from_secs(2);

/// Runs `work`, calling `tell` once if it takes longer than `patience`. A
/// keyring may be asking for permission on a screen the user cannot see, as
/// over SSH.
fn patiently<T>(patience: Duration, tell: impl FnOnce() + Send, work: impl FnOnce() -> T) -> T {
    let (done, waiting) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            if waiting.recv_timeout(patience) == Err(RecvTimeoutError::Timeout) {
                tell();
            }
        });
        let result = work();
        drop(done);
        result
    })
}

/// Connects to the configured server if its password is at hand and accepted;
/// otherwise says what the login view starts with. Never asks on the console.
pub(crate) fn opening(profile: &dyn Profile, runtime: &Runtime, lang: Lang) -> Result<Opening> {
    let config = profile.load()?;
    let Some(server) = profile.server(&config) else {
        return Ok(Opening::Ask(prompt(config.server.as_ref())));
    };
    let mut ask = prompt(Some(&server));
    let tell = || eprintln!("{}", Text::KeyringWaiting.get(lang));
    let Some(password) = patiently(PATIENCE, tell, || profile.find_password(&server))? else {
        return Ok(Opening::Ask(ask));
    };
    let source = SubsonicSource::new(&server.url, &server.username, password)?
        .transcoding(transcoding(&config));
    match runtime.block_on(source.ping()) {
        Ok(()) => Ok(Opening::Ready(Arc::new(source))),
        Err(error @ SourceError::Auth) => {
            ask.problem = Some(refusal(&error, lang));
            Ok(Opening::Ask(ask))
        }
        Err(error) => Err(could_not_connect(lang, &error.message(lang)).into()),
    }
}

/// The login view with the data of `server` already written.
pub(crate) fn prompt(server: Option<&Server>) -> Prompt {
    Prompt {
        server: server.map(|s| s.url.clone()).unwrap_or_default(),
        username: server.map(|s| s.username.clone()).unwrap_or_default(),
        problem: None,
    }
}

/// The message of a failed connection and the field it points at.
fn refusal(error: &SourceError, lang: Lang) -> Refusal {
    let (field, message) = match error {
        SourceError::Auth => (
            Some(Field::Password),
            Text::BadCredentials.get(lang).to_owned(),
        ),
        other => {
            let invalid = matches!(other, SourceError::Network(Reason::InvalidAddress));
            (
                invalid.then_some(Field::Server),
                could_not_connect(lang, &other.message(lang)),
            )
        }
    };
    Refusal { field, message }
}

/// Checks what was entered in the login view.
pub(crate) fn attempt(
    credentials: Credentials,
    transcoding: Option<Transcoding>,
    lang: Lang,
) -> Attempt {
    Box::pin(async move {
        // The address is written to the configuration file as typed.
        if holds_credentials(&credentials.server) {
            return Err(Refusal {
                field: Some(Field::Server),
                message: Text::CredentialsInUrl.get(lang).to_owned(),
            });
        }
        let source = SubsonicSource::new(
            &credentials.server,
            &credentials.username,
            credentials.password,
        )
        .map_err(|error| refusal(&error, lang))?
        .transcoding(transcoding);
        source.ping().await.map_err(|error| refusal(&error, lang))?;
        Ok(Arc::new(source) as Arc<dyn MusicSource>)
    })
}

/// Saves an accepted login: the password in the keyring and the server in the
/// configuration, unless it is what the view was opened with (`shown`), which
/// may come from the environment. Returns whether the password was stored.
pub(crate) fn keep(
    profile: &dyn Profile,
    entered: &Credentials,
    shown: Option<(String, String)>,
) -> Result<bool> {
    let mut config = profile.load()?;
    let server = account(
        config.server.as_ref(),
        entered.server.clone(),
        entered.username.clone(),
    );
    let stored = profile.store_password(&server, &entered.password).is_ok();
    let unchanged = shown.is_some_and(|(url, user)| url == server.url && user == server.username);
    if !unchanged {
        config.server = Some(server);
        profile.save(&config)?;
    }
    Ok(stored)
}

/// The server entry for an address and a user. The `password_command` of the
/// `current` one stays only if both are the same.
fn account(current: Option<&Server>, url: String, username: String) -> Server {
    let password_command = current
        .filter(|s| s.url == url && s.username == username)
        .and_then(|s| s.password_command.clone());
    Server {
        url,
        username,
        password_command,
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
    connect(
        runtime,
        &server,
        password,
        transcoding(&config),
        console.lang,
    )
}

/// What the configuration asks to have transcoded.
pub(crate) fn transcoding(config: &Config) -> Option<Transcoding> {
    let (format, max_bit_rate) = config.transcoding()?;
    Some(Transcoding {
        format,
        max_bit_rate,
    })
}

/// Asks for the server data, checks it and saves it.
pub(crate) fn login(
    profile: &dyn Profile,
    console: &mut Console<'_>,
    runtime: &Runtime,
) -> Result<Arc<dyn MusicSource>> {
    let mut config = profile.load()?;
    let current = config.server.take();
    let lang = console.lang;
    let url = console.ask(
        Text::ServerPrompt.get(lang),
        current.as_ref().map(|s| s.url.as_str()),
    )?;
    // The address is written to the configuration file as typed.
    if holds_credentials(&url) {
        bail!("{}", Text::CredentialsInUrl.get(lang));
    }
    let username = console.ask(
        Text::UserPrompt.get(lang),
        current.as_ref().map(|s| s.username.as_str()),
    )?;
    let server = account(current.as_ref(), url, username);
    let password = console.ask_password(&server)?;
    let asked = transcoding(&config);
    let source = connect(runtime, &server, password.clone(), asked, lang)?;
    writeln!(console.output, "{}", Text::Connected.get(lang))?;
    if profile.store_password(&server, &password).is_err() {
        let config_file = profile.path()?.display().to_string();
        writeln!(console.output, "{}", no_keyring(lang, &config_file))?;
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
        bail!("{}", Text::NoServer.get(console.lang));
    };
    profile.forget_password(&server)?;
    writeln!(
        console.output,
        "{}",
        Text::PasswordForgotten.get(console.lang)
    )?;
    Ok(())
}

fn connect(
    runtime: &Runtime,
    server: &Server,
    password: SecretString,
    transcoding: Option<Transcoding>,
    lang: Lang,
) -> Result<Arc<dyn MusicSource>> {
    let source =
        SubsonicSource::new(&server.url, &server.username, password)?.transcoding(transcoding);
    runtime
        .block_on(source.ping())
        .map_err(|error| match error {
            SourceError::Auth => Error::from(Text::BadCredentials.get(lang)),
            other => could_not_connect(lang, &other.message(lang)).into(),
        })?;
    Ok(Arc::new(source))
}

#[cfg(test)]
mod tests;
