//! Entry point of the `airsonic-cli` binary: command line and wiring.

use std::io::{IsTerminal, Write};
use std::sync::{Arc, mpsc::Receiver};

use acli_app::{Action, Motion, Repeat, Settings, State, Viz};
use acli_config::{Config, Preferences, Server};
use acli_desktop::{MediaCommand, MediaControls, NowPlaying, Status};
use acli_domain::{MusicSource, PlayState, Player, SourceError};
use acli_player::NativePlayer;
use acli_subsonic::SubsonicSource;
use acli_tui::{Memory, Remote};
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
    let remote = MediaControls::start()
        .map(|(controls, commands)| Box::new(Desktop { controls, commands }) as Box<dyn Remote>);
    let memory = Memory {
        settings: settings(Preferences::load(), player.status().volume),
        still: no_motion(),
        // Failing to remember is not worth interrupting the music.
        save: Box::new(|settings| {
            let _ = preferences(settings).save();
        }),
    };
    acli_tui::run(
        source,
        Arc::new(player),
        events,
        runtime.handle().clone(),
        remote,
        memory,
    )?;
    Ok(())
}

const REPEAT: [(Repeat, &str); 3] = [
    (Repeat::Off, "off"),
    (Repeat::All, "all"),
    (Repeat::One, "one"),
];
const VIZ: [(Viz, &str); 4] = [
    (Viz::Spectrum, "spectrum"),
    (Viz::Mirror, "mirror"),
    (Viz::Scope, "scope"),
    (Viz::Off, "off"),
];
const MOTION: [(Motion, &str); 3] = [
    (Motion::Full, "full"),
    (Motion::Reduced, "reduced"),
    (Motion::Off, "off"),
];

/// The value called `name`, or the default one.
fn named<T: Copy + Default>(table: &[(T, &str)], name: Option<&str>) -> T {
    let found = table.iter().find(|(_, n)| Some(*n) == name);
    found.map_or_else(T::default, |(value, _)| *value)
}

fn name_of<T: PartialEq>(table: &[(T, &str)], value: T) -> Option<String> {
    table
        .iter()
        .find(|(v, _)| *v == value)
        .map(|(_, name)| (*name).to_owned())
}

/// What the interface starts with.
fn settings(saved: Preferences, volume: f32) -> Settings {
    Settings {
        volume: saved
            .volume
            .map_or(volume, |v| f32::from(v.min(100)) / 100.0),
        shuffle: saved.shuffle.unwrap_or(false),
        repeat: named(&REPEAT, saved.repeat.as_deref()),
        hide_sidebar: !saved.library.unwrap_or(true),
        hide_stage: !saved.stage.unwrap_or(true),
        hide_cover: !saved.cover.unwrap_or(true),
        viz: named(&VIZ, saved.visualiser.as_deref()),
        motion: named(&MOTION, saved.animations.as_deref()),
        character: saved.character,
        scene: saved.scene,
    }
}

/// The form written to disk.
fn preferences(settings: &Settings) -> Preferences {
    Preferences {
        volume: Some((settings.volume.clamp(0.0, 1.0) * 100.0).round() as u8),
        shuffle: Some(settings.shuffle),
        repeat: name_of(&REPEAT, settings.repeat),
        library: Some(!settings.hide_sidebar),
        stage: Some(!settings.hide_stage),
        cover: Some(!settings.hide_cover),
        visualiser: name_of(&VIZ, settings.viz),
        animations: name_of(&MOTION, settings.motion),
        character: settings.character.clone(),
        scene: settings.scene.clone(),
    }
}

/// Whether `NO_MOTION` asks for a still interface.
fn no_motion() -> bool {
    std::env::var_os("NO_MOTION").is_some_and(|v| !v.is_empty())
}

/// Connects the desktop media controls with the interface.
struct Desktop {
    controls: MediaControls,
    commands: Receiver<MediaCommand>,
}

impl Remote for Desktop {
    fn actions(&mut self) -> Vec<Action> {
        self.commands
            .try_iter()
            .map(|command| match command {
                MediaCommand::PlayPause => Action::PlayPause,
                MediaCommand::Play => Action::Play,
                MediaCommand::Pause => Action::Pause,
                MediaCommand::Stop => Action::Stop,
                MediaCommand::Next => Action::Next,
                MediaCommand::Previous => Action::Previous,
                MediaCommand::SeekBy(micros) => Action::SeekBy(micros),
                MediaCommand::SetPosition(to) => Action::SeekTo(to),
                MediaCommand::SetVolume(volume) => Action::SetVolume(volume),
                MediaCommand::Quit => Action::Quit,
            })
            .collect()
    }

    fn publish(&mut self, state: &State) {
        let entry = state.queue.current_entry();
        let song = entry.map(|e| &e.song);
        self.controls.update(&NowPlaying {
            track: entry.map(|e| e.token),
            title: song.map(|s| s.title.as_str()),
            artist: song.and_then(|s| s.artist.as_deref()),
            album: song.and_then(|s| s.album.as_deref()),
            duration: state.status.duration.or_else(|| song?.duration),
            status: match state.status.state {
                PlayState::Playing | PlayState::Loading => Status::Playing,
                PlayState::Paused => Status::Paused,
                PlayState::Stopped => Status::Stopped,
            },
            position: state.status.position,
            volume: state.status.volume,
        });
    }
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
    runtime
        .block_on(source.ping())
        .map_err(|error| match error {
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
