//! Entry point of the `airsonic-cli` binary: command line and wiring.
//!
//! Only what needs real hardware or a real terminal lives here.

mod desktop;
mod error;
mod saved;
mod session;

use std::io::{ErrorKind, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;

use acli_config::{Config, Preferences};
use acli_desktop::MediaControls;
use acli_domain::{Lang, MusicSource, Player, Text};
use acli_player::NativePlayer;
use acli_tui::Remote;
use clap::{Parser, Subcommand};
use secrecy::SecretString;

use crate::desktop::Desktop;
use crate::error::{Result, bail, report};
use crate::session::{Console, System};

/// Terminal music client for Subsonic-compatible servers.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Language of the interface and messages [default: config, then locale].
    #[arg(long, global = true, value_name = "es|en", value_parser = parse_lang)]
    lang: Option<Lang>,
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

fn parse_lang(code: &str) -> std::result::Result<Lang, String> {
    Lang::parse(code).ok_or_else(|| "use es or en".to_owned())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // A broken configuration is reported later, by whoever needs it.
    let configured = Config::load().ok().and_then(|config| config.language());
    let lang = session::language(cli.lang, configured, |name| std::env::var(name).ok());
    match run(cli, lang) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "{}", report(error.as_ref(), lang));
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli, lang: Lang) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout());
    let mut console = Console {
        lang,
        input: &mut input,
        output: &mut output,
        password: &mut |prompt| read_password(prompt, lang),
    };
    match cli.command {
        Some(Command::Login) => session::login(&System, &mut console, &runtime).map(drop),
        Some(Command::Logout) => session::logout(&System, &mut console),
        None => {
            let source = session::open(&System, &mut console, &runtime)?;
            interface(source, &runtime, lang)
        }
    }
}

/// Plays through the sound card and takes over the terminal.
fn interface(
    source: Arc<dyn MusicSource>,
    runtime: &tokio::runtime::Runtime,
    lang: Lang,
) -> Result<()> {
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
        lang,
    )?;
    Ok(())
}

/// Reads a password from the terminal without showing it.
fn read_password(prompt: &str, lang: Lang) -> Result<SecretString> {
    if !std::io::stdin().is_terminal() {
        bail!("{}", Text::MissingPassword.get(lang));
    }
    match acli_tui::read_hidden(prompt) {
        Err(error) if error.kind() == ErrorKind::Interrupted => {
            bail!("{}", Text::Cancelled.get(lang))
        }
        password => Ok(SecretString::from(password?)),
    }
}
