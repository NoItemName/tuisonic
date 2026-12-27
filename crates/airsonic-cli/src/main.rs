//! Entry point of the `airsonic-cli` binary: command line and wiring.
//!
//! Only what needs real hardware or a real terminal lives here.

mod desktop;
mod saved;
mod session;

use std::io::IsTerminal;
use std::sync::Arc;

use acli_config::Preferences;
use acli_desktop::MediaControls;
use acli_domain::{MusicSource, Player};
use acli_player::NativePlayer;
use acli_tui::Remote;
use clap::{Parser, Subcommand};
use color_eyre::eyre::{Result, bail};
use secrecy::SecretString;

use crate::desktop::Desktop;
use crate::session::{Console, System};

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
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout());
    let mut console = Console {
        input: &mut input,
        output: &mut output,
        password: &mut read_password,
    };
    match cli.command {
        Some(Command::Login) => session::login(&System, &mut console, &runtime).map(drop),
        Some(Command::Logout) => session::logout(&System, &mut console),
        None => {
            let source = session::open(&System, &mut console, &runtime)?;
            interface(source, &runtime)
        }
    }
}

/// Plays through the sound card and takes over the terminal.
fn interface(source: Arc<dyn MusicSource>, runtime: &tokio::runtime::Runtime) -> Result<()> {
    let (player, events) = NativePlayer::new()?;
    let remote = MediaControls::start()
        .map(|(controls, commands)| Box::new(Desktop { controls, commands }) as Box<dyn Remote>);
    let memory = saved::memory(
        Preferences::load(),
        player.status().volume,
        std::env::var_os("NO_MOTION"),
        acli_config::data_dir(),
        // Failing to remember is not worth interrupting the music.
        |preferences| drop(preferences.save()),
    );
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

/// Reads a password from the terminal without showing it.
fn read_password(prompt: &str) -> Result<SecretString> {
    if !std::io::stdin().is_terminal() {
        bail!("falta la contraseña: usá AIRSONIC_PASSWORD o password_command");
    }
    Ok(SecretString::from(rpassword::prompt_password(prompt)?))
}
