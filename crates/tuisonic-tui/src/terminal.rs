//! The real terminal. Only what needs one lives here; everything else is
//! driven through `Backend` and [`Input`], which tests replace.

use std::{
    io,
    sync::{Arc, Mutex, mpsc::Receiver},
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
        EnableFocusChange, EnableMouseCapture, Event,
    },
    execute,
};
use ratatui::{DefaultTerminal, backend::Backend};
use ratatui_image::picker::{Picker, ProtocolType, cap_parser::QueryStdioOptions};
use tokio::runtime::Handle;
use tuisonic_domain::{Lang, MusicSource, Player, PlayerEvent, ThemeSpec, background_failed};

use crate::{
    Input, Memory, Remote, Shell, cover,
    login::{Connect, End, Entered, Prompt, View},
    picture::{self, Pictures},
    stage,
    theme::Themes,
};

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

    fn cell(&self, known: (u32, u32)) -> Option<(u32, u32)> {
        let window = crossterm::terminal::window_size().ok()?;
        let cells = (window.columns, window.rows);
        picture::cell_size(cells, (window.width, window.height), known)
    }
}

/// Asks the terminal what it supports. Call in the alternate screen, before
/// reading events.
fn graphics() -> cover::Graphics {
    let options = QueryStdioOptions {
        timeout_ms: QUERY_MS,
        kitty_compression: true,
        ..QueryStdioOptions::default()
    };
    let picker = Picker::from_query_stdio_with_options(options)
        .ok()
        .filter(|p| p.protocol_type() != ProtocolType::Halfblocks);
    cover::Graphics::new(picker)
}

/// Panics of threads other than the one that draws. Those do not end the
/// program, so they must not tear the screen down either.
struct Background {
    drawing: ThreadId,
    /// Where they happened. The message is left out: it could hold anything.
    places: Mutex<Vec<String>>,
}

impl Background {
    fn new() -> Self {
        Self {
            drawing: thread::current().id(),
            places: Mutex::default(),
        }
    }

    /// Takes note of a panic of the current thread, at `place`, for later.
    /// Returns `false` if it is the drawing thread, whose panics are fatal.
    fn take(&self, place: Option<String>) -> bool {
        if thread::current().id() == self.drawing {
            return false;
        }
        if let Ok(mut places) = self.places.lock() {
            places.push(place.unwrap_or_else(|| "?".into()));
        }
        true
    }

    /// Tells what happened, once the screen is free.
    fn report(&self, mut out: impl io::Write, lang: Lang) -> io::Result<()> {
        let places = self.places.lock().map(|p| p.clone()).unwrap_or_default();
        for place in places {
            writeln!(out, "{}", background_failed(lang, &place))?;
        }
        Ok(())
    }
}

/// The terminal taken over by the interface. Dropping it gives it back, also
/// on error; a panic of this thread does the same.
pub struct Screen {
    terminal: DefaultTerminal,
    graphics: cover::Graphics,
    background: Arc<Background>,
    lang: Lang,
}

impl Screen {
    /// Takes over the terminal to show the interface in `lang`.
    pub fn open(lang: Lang) -> io::Result<Self> {
        let terminal = ratatui::try_init()?;
        // ratatui restores the screen on panic; the rest is ours to undo.
        let previous = std::panic::take_hook();
        let background = Arc::new(Background::new());
        let elsewhere = Arc::clone(&background);
        std::panic::set_hook(Box::new(move |info| {
            if elsewhere.take(info.location().map(ToString::to_string)) {
                return;
            }
            release();
            previous(info);
        }));
        let mut screen = Self {
            terminal,
            graphics: cover::Graphics::default(),
            background,
            lang,
        };
        // Before anything reads the terminal: the answer comes on standard input.
        screen.graphics = graphics();
        execute!(io::stdout(), EnableMouseCapture, EnableFocusChange)?;
        Ok(screen)
    }

    /// Asks for the server, user and password until a connection is made.
    /// `None` if the user gave up. `theme` and `themes` choose the colours.
    pub fn login<'a>(
        &mut self,
        prompt: Prompt,
        theme: Option<&str>,
        themes: &[ThemeSpec],
        runtime: Handle,
        connect: &'a mut Connect<'a>,
    ) -> io::Result<Option<Entered>> {
        let mut known = Themes::default();
        known.add(themes);
        let theme = known.get(theme.unwrap_or_default());
        let mut view = View::new(prompt, self.lang, theme, runtime, connect);
        // Pasted text arrives whole, and a line break in it submits nothing.
        execute!(io::stdout(), EnableBracketedPaste)?;
        let end = loop {
            match view.turn(&mut self.terminal, &mut Keyboard) {
                Ok(None) => {}
                Ok(Some(end)) => break Ok(end),
                Err(error) => break Err(error),
            }
        };
        execute!(io::stdout(), DisableBracketedPaste)?;
        Ok(match end? {
            End::Entered(entered) => Some(entered),
            End::Left => None,
        })
    }

    /// Runs the interface until the user quits.
    pub fn run(
        mut self,
        source: Arc<dyn MusicSource>,
        player: Arc<dyn Player>,
        events: Receiver<PlayerEvent>,
        runtime: Handle,
        remote: Option<Box<dyn Remote>>,
        memory: Memory,
    ) -> io::Result<()> {
        let scenery = stage::Scenery::load(memory.art.as_deref(), self.lang);
        let mut shell = Shell::new(source, player, runtime, scenery, Instant::now());
        shell.state.lang = self.lang;
        shell.remote = remote;
        shell.recall(memory);
        shell.graphics = std::mem::take(&mut self.graphics);
        // A way back to blocks for terminals that say more than they can do.
        if std::env::var_os("TUISONIC_BLOCKS").is_none_or(|v| v.is_empty()) {
            shell.scenery.pictures = shell.graphics.animated().map(Pictures::new);
        }
        // Whatever was on screen, such as the login view, is drawn over in full.
        // Not `Terminal::clear`, which asks the terminal where the cursor is.
        self.terminal.backend_mut().clear()?;
        self.terminal.swap_buffers();
        shell.main_loop(&mut self.terminal, &events, &mut Keyboard)
    }
}

/// Undoes the modes ratatui does not know about.
fn release() {
    let _ = execute!(
        io::stdout(),
        DisableBracketedPaste,
        DisableMouseCapture,
        DisableFocusChange
    );
}

impl Drop for Screen {
    fn drop(&mut self) {
        release();
        let _ = ratatui::try_restore();
        let _ = self.background.report(io::stderr(), self.lang);
    }
}

#[cfg(test)]
mod tests;
