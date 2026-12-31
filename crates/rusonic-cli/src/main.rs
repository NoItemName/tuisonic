//! Entry point of the `rusonic-cli` binary: command line and wiring.
//!
//! Only what needs real hardware or a real terminal lives here.

mod art;
mod control;
mod desktop;
mod error;
mod mcp;
mod queue_file;
mod saved;
mod session;

use std::io::{ErrorKind, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;

use rusonic_cli_config::{Config, Preferences};
use rusonic_cli_desktop::MediaControls;
use rusonic_cli_domain::{Lang, Player, Text, no_keyring};
use rusonic_cli_player::NativePlayer;
use rusonic_cli_tui::{Remote, Screen};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use secrecy::SecretString;

use crate::control::{Control, Remotes};
use crate::desktop::Desktop;
use crate::error::{Result, bail, report};
use crate::queue_file::Account;
use crate::session::{Console, Opening, System};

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
    // Before anything reads the config, state or data folders.
    rusonic_cli_config::migrate_legacy_dirs();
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
        return art::run(action, rusonic_cli_config::data_dir(), lang, &mut out);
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
    // Without a terminal on both ends, whatever is missing is asked on the console.
    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let opening = match cli.command {
        Some(Command::Logout) => return session::logout(&System, &mut console),
        Some(Command::Login) if interactive => {
            let config = Config::load()?;
            Opening::Ask(session::prompt(config.server.as_ref()))
        }
        Some(Command::Login) => Opening::Ready(session::login(&System, &mut console, &runtime)?),
        _ if interactive => session::opening(&System, &runtime, lang)?,
        _ => Opening::Ready(session::open(&System, &mut console, &runtime)?),
    };
    // `login` always writes the server; otherwise only what was changed.
    let login = matches!(cli.command, Some(Command::Login));
    drop(input);
    interface(opening, login, &runtime, lang)
}

/// Takes over the terminal, asks for the server if needed and plays through
/// the sound card.
fn interface(
    opening: Opening,
    login: bool,
    runtime: &tokio::runtime::Runtime,
    lang: Lang,
) -> Result<()> {
    // First, so that a wrong key is told before anything else starts.
    let keys = saved::keymap(&Config::load()?, lang)?;
    // Before the screen: the audio libraries may print while opening. With the
    // login view ahead, it waits, so that logging in needs no sound device.
    let audio = match opening {
        Opening::Ready(_) => Some(NativePlayer::new()?),
        Opening::Ask(_) => None,
    };
    let (preferences, warning) = Preferences::load();
    if let Some(warning) = warning {
        eprintln!("{}", warning.message(lang));
    }
    let (themes, problems) = rusonic_cli_config::load_themes();
    let mut warnings: Vec<_> = problems.iter().map(|p| p.message(lang)).collect();
    let mut screen = Screen::open(lang)?;
    // Told after the screen is given back.
    let mut not_kept = None;
    // Whose queue is remembered.
    let account;
    let source = match opening {
        Opening::Ready(source) => {
            let config = Config::load().unwrap_or_default();
            let server = if login {
                config.server.clone()
            } else {
                config.resolve_server()
            };
            account = server.map(|s| Account::new(&s.url, &s.username));
            source
        }
        Opening::Ask(prompt) => {
            let shown = (!login).then(|| (prompt.server.clone(), prompt.username.clone()));
            let asked = session::transcoding(&Config::load()?);
            let mut connect = |credentials| session::attempt(credentials, asked, lang);
            let Some(entered) = screen.login(
                prompt,
                preferences.theme.as_deref(),
                &themes,
                runtime.handle().clone(),
                &mut connect,
            )?
            else {
                bail!("{}", Text::Cancelled.get(lang));
            };
            if !session::keep(&System, &entered.credentials, shown)? {
                warnings.push(Text::PasswordNotKept.get(lang).to_owned());
                not_kept = Some(Config::path()?.display().to_string());
            }
            let entered_as = &entered.credentials;
            account = Some(Account::new(&entered_as.server, &entered_as.username));
            entered.source
        }
    };
    let (player, events) = match audio {
        Some(audio) => audio,
        None => NativePlayer::new()?,
    };
    // Only now, so that nothing outside reaches the program before it is logged in.
    let desktop = MediaControls::start()
        .map(|(controls, commands)| Box::new(Desktop { controls, commands }) as Box<dyn Remote>);
    let mut remotes: Vec<_> = desktop.into_iter().collect();
    // Its socket is removed when the interface drops it.
    let control = Control::open(&control::user_places());
    if control.is_err() {
        warnings.push(Text::NoControl.get(lang).to_owned());
    }
    if let Ok(Some(control)) = control {
        remotes.push(Box::new(control));
    }
    let mut memory = saved::memory(
        preferences,
        // The session has already read and checked this file.
        &Config::load().unwrap_or_default(),
        player.status().volume,
        std::env::var_os("NO_MOTION"),
        rusonic_cli_config::data_dir(),
        // Failing to remember is not worth interrupting the music.
        |preferences| drop(preferences.save()),
    );
    let (queue, unreadable) = queue_file::memory(rusonic_cli_config::state_dir(), account);
    if unreadable {
        warnings.push(Text::QueueUnreadable.get(lang).to_owned());
    }
    memory.queue = queue;
    memory.themes = themes;
    memory.warnings = warnings;
    memory.keys = keys;
    let result = screen.run(
        source,
        Arc::new(player),
        events,
        runtime.handle().clone(),
        Some(Box::new(Remotes(remotes))),
        memory,
    );
    if let Some(config_file) = not_kept {
        println!("{}", no_keyring(lang, &config_file));
    }
    result?;
    Ok(())
}

/// Reads a password from the terminal without showing it.
fn read_password(prompt: &str, lang: Lang) -> Result<SecretString> {
    if !std::io::stdin().is_terminal() {
        bail!("{}", Text::MissingPassword.get(lang));
    }
    match rusonic_cli_tui::read_hidden(prompt) {
        Err(error) if error.kind() == ErrorKind::Interrupted => {
            bail!("{}", Text::Cancelled.get(lang))
        }
        password => Ok(SecretString::from(password?)),
    }
}
