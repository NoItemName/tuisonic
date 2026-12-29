//! Entry point of the `airsonic-cli` binary: command line and wiring.
//!
//! Only what needs real hardware or a real terminal lives here.

mod art;
mod control;
mod desktop;
mod error;
mod mcp;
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
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use secrecy::SecretString;

use crate::control::{Control, Remotes};
use crate::desktop::Desktop;
use crate::error::{Result, bail, report};
use crate::session::{Console, System};

/// Terminal music client for Subsonic-compatible servers.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Language of the interface and messages [default: config, then locale].
    #[arg(long, global = true, value_name = "es|en", value_parser = |code: &str| parse_lang(code, Lang::En))]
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
    /// Let an agent control the open interface (MCP server on stdio).
    Mcp,
    /// List, check and preview the pixel art.
    Art {
        #[command(subcommand)]
        action: art::Action,
    },
}

/// `lang` is the one in effect without `--lang`, for the hint.
fn parse_lang(code: &str, lang: Lang) -> std::result::Result<Lang, String> {
    Lang::parse(code).ok_or_else(|| Text::UseEsOrEn.get(lang).to_owned())
}

/// The command line, or the exit clap asks for.
fn command_line(lang: Lang) -> Cli {
    let matches = Cli::command()
        .mut_arg("lang", |arg| {
            arg.value_parser(move |code: &str| parse_lang(code, lang))
        })
        .get_matches();
    Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit())
}

fn main() -> ExitCode {
    // A broken configuration is reported later, by whoever needs it.
    let configured = Config::load().ok().and_then(|config| config.language());
    let env = |name: &str| std::env::var(name).ok();
    let cli = command_line(session::language(None, configured, env));
    let lang = session::language(cli.lang, configured, env);
    match run(cli, lang) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "{}", report(error.as_ref(), lang));
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli, lang: Lang) -> Result<()> {
    // Needs no server, password or sound: it only talks to the open interface.
    if matches!(cli.command, Some(Command::Mcp)) {
        let places = control::user_places();
        mcp::serve(
            std::io::stdin().lock(),
            std::io::stdout().lock(),
            lang,
            |tool, arguments| control::forward(&places, tool, arguments, lang),
        )?;
        return Ok(());
    }
    // Reads the art folder only: no server, password or sound either.
    if let Some(Command::Art { action }) = &cli.command {
        let mut out = std::io::stdout().lock();
        return art::run(action, acli_config::data_dir(), lang, &mut out);
    }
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
        Some(Command::Login) => {
            let source = session::login(&System, &mut console, &runtime)?;
            interface(source, &runtime, lang)
        }
        Some(Command::Logout) => session::logout(&System, &mut console),
        _ => {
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
    let desktop = MediaControls::start()
        .map(|(controls, commands)| Box::new(Desktop { controls, commands }) as Box<dyn Remote>);
    let mut remotes: Vec<_> = desktop.into_iter().collect();
    // Its socket is removed when the interface drops it.
    let control = Control::open(&control::user_places());
    let no_control = control.is_err();
    if let Ok(Some(control)) = control {
        remotes.push(Box::new(control));
    }
    let (preferences, warning) = Preferences::load();
    if let Some(warning) = warning {
        eprintln!("{}", warning.message(lang));
    }
    let mut memory = saved::memory(
        preferences,
        // The session has already read and checked this file.
        &Config::load().unwrap_or_default(),
        player.status().volume,
        std::env::var_os("NO_MOTION"),
        acli_config::data_dir(),
        // Failing to remember is not worth interrupting the music.
        |preferences| drop(preferences.save()),
    );
    let (themes, problems) = acli_config::load_themes();
    memory.themes = themes;
    memory.warnings = problems.iter().map(|p| p.message(lang)).collect();
    if no_control {
        memory.warnings.push(Text::NoControl.get(lang).to_owned());
    }
    acli_tui::run(
        source,
        Arc::new(player),
        events,
        runtime.handle().clone(),
        Some(Box::new(Remotes(remotes))),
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
