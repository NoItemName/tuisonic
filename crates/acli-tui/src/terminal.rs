//! The real terminal. Only what needs one lives here; everything else is
//! driven through `Backend` and [`Input`], which tests replace.

use std::{
    io,
    path::PathBuf,
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

use acli_domain::{MusicSource, Player, PlayerEvent};
use crossterm::{
    event::{
        self, DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture, Event,
    },
    execute,
};
use ratatui_image::picker::{Picker, ProtocolType, cap_parser::QueryStdioOptions};
use tokio::runtime::Handle;

use crate::{Input, Memory, Remote, Shell, cover, stage};

/// How long the terminal has to answer the capability query.
const QUERY_MS: i32 = 800;

struct Keyboard;

impl Input for Keyboard {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn poll(&mut self, timeout: Duration) -> io::Result<bool> {
        event::poll(timeout)
    }

    fn read(&mut self) -> io::Result<Event> {
        event::read()
    }
}

/// Asks the terminal what it supports. Call in the alternate screen, before
/// reading events.
fn graphics() -> cover::Graphics {
    let options = QueryStdioOptions {
        timeout_ms: QUERY_MS,
        ..QueryStdioOptions::default()
    };
    let picker = Picker::from_query_stdio_with_options(options)
        .ok()
        .filter(|p| p.protocol_type() != ProtocolType::Halfblocks);
    cover::Graphics::new(picker)
}

/// Where the user's own art lives.
fn personal_art() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.data_dir().join("airsonic-cli"))
}

/// Runs the interface until the user quits. The terminal is restored on exit,
/// on error and on panic.
pub fn run(
    source: Arc<dyn MusicSource>,
    player: Arc<dyn Player>,
    events: Receiver<PlayerEvent>,
    runtime: Handle,
    remote: Option<Box<dyn Remote>>,
    memory: Memory,
) -> io::Result<()> {
    let mut terminal = ratatui::try_init()?;
    // ratatui restores the screen on panic; mouse capture is ours to undo.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableMouseCapture, DisableFocusChange);
        previous(info);
    }));
    // Before anything reads the terminal: the answer comes on standard input.
    let graphics = graphics();
    let result = execute!(io::stdout(), EnableMouseCapture, EnableFocusChange).and_then(|()| {
        let scenery = stage::Scenery::load(personal_art().as_deref());
        let mut shell = Shell::new(source, player, runtime, scenery, Instant::now());
        shell.remote = remote;
        shell.recall(memory);
        shell.graphics = graphics;
        shell.main_loop(&mut terminal, &events, &mut Keyboard)
    });
    let _ = execute!(io::stdout(), DisableMouseCapture, DisableFocusChange);
    ratatui::try_restore()?;
    result
}
