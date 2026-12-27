//! Entry point of the `airsonic-cli` binary: command line and wiring.

use std::io::{IsTerminal, Write};
use std::sync::Arc;

use acli_config::{Config, Server};
use acli_domain::{MusicSource, SourceError};
use acli_player::NativePlayer;
use acli_subsonic::SubsonicSource;
use clap::{Parser, Subcommand};
use color_eyre::eyre::{Result, bail, eyre};
use secrecy::SecretString;

/// Terminal music client for Subsonic-compatible servers.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Configure the server and store the password in the system keyring.
    Login,
    /// Forget the stored password.
    Logout,
}

fn main() -> Result<()> {
    color_eyre::install()?;
    let cli = Cli::parse();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    match cli.command {
        Some(Command::Login) => login(&runtime).map(|_| ()),
        Some(Command::Logout) => logout(),
        None => play(&runtime),
    }
}

/// Opens the interface, asking for whatever is missing first.
fn play(runtime: &tokio::runtime::Runtime) -> Result<()> {
    let config = Config::load()?;
    let source = match config.resolve_server() {
        None => login(runtime)?,
        Some(server) => {
            let password = match acli_config::find_password(&server)? {
                Some(password) => password,
                None => ask_password(&server)?,
            };
            connect(runtime, &server, password)?
        }
    };
    let (player, events) = NativePlayer::new()?;
    acli_tui::run(
        source,
        Arc::new(player),
        events,
        runtime.handle().clone(),
    )?;
    Ok(())
}

/// Asks for the server data, checks it and saves it.
fn login(runtime: &tokio::runtime::Runtime) -> Result<Arc<dyn MusicSource>> {
    let mut config = Config::load()?;
    let current = config.server.take();
    let url = ask(
        "Servidor (https://…)",
        current.as_ref().map(|s| s.url.as_str()),
    )?;
    let username = ask("Usuario", current.as_ref().map(|s| s.username.as_str()))?;
    let password_command = current
        .filter(|s| s.url == url && s.username == username)
        .and_then(|s| s.password_command);
    let server = Server {
        url,
        username,
        password_command,
    };
    let password = ask_password(&server)?;
    let source = connect(runtime, &server, password.clone())?;
    println!("Conectado.");
    if acli_config::store_password(&server, &password).is_err() {
        println!(
            "No hay un llavero disponible: la contraseña no se guardó y se va a pedir en cada \
             inicio.\nPara evitarlo, agregá password_command en {}",
            Config::path()?.display()
        );
    }
    config.server = Some(server);
    config.save()?;
    Ok(source)
}

fn logout() -> Result<()> {
    let Some(server) = Config::load()?.server else {
        bail!("no hay ningún servidor configurado");
    };
    acli_config::forget_password(&server)?;
    println!("Contraseña olvidada.");
    Ok(())
}

fn connect(
    runtime: &tokio::runtime::Runtime,
    server: &Server,
    password: SecretString,
) -> Result<Arc<dyn MusicSource>> {
    let source = SubsonicSource::new(&server.url, &server.username, password)?;
    runtime.block_on(source.ping()).map_err(|error| match error {
        SourceError::Auth => eyre!("usuario o contraseña incorrectos"),
        other => eyre!("no se pudo conectar: {other}"),
    })?;
    Ok(Arc::new(source))
}

fn ask_password(server: &Server) -> Result<SecretString> {
    if !std::io::stdin().is_terminal() {
        bail!("falta la contraseña: usá AIRSONIC_PASSWORD o password_command");
    }
    let password = rpassword::prompt_password(format!("Contraseña de {}: ", server.username))?;
    Ok(SecretString::from(password))
}

fn ask(label: &str, default: Option<&str>) -> Result<String> {
    match default {
        Some(value) => print!("{label} [{value}]: "),
        None => print!("{label}: "),
    }
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    match (line.trim(), default) {
        ("", Some(value)) => Ok(value.to_owned()),
        ("", None) => bail!("{label}: falta el dato"),
        (value, _) => Ok(value.to_owned()),
    }
}
