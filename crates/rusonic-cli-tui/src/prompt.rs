//! Reads a line from the terminal without showing it.

use std::io::{self, Write};

use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    terminal::{disable_raw_mode, enable_raw_mode},
};

/// Room reserved up front, so that a password is not left behind in memory
/// each time the text would have to move to grow.
const ROOM: usize = 256;

/// Raw mode, for as long as this lives.
struct Raw;

impl Raw {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

/// Shows `prompt` on the terminal and reads a line without echoing it. Ctrl+C
/// and Ctrl+D cancel, with [`io::ErrorKind::Interrupted`].
pub fn read_hidden(prompt: &str) -> io::Result<String> {
    let mut out = io::stdout();
    // Before the prompt: whatever is typed once it shows must not be echoed.
    let raw = Raw::enter()?;
    write!(out, "{prompt}")?;
    out.flush()?;
    let line = line(event::read);
    drop(raw);
    writeln!(out)?;
    line
}

/// Edits a line with the events from `read` until Enter.
fn line(mut read: impl FnMut() -> io::Result<Event>) -> io::Result<String> {
    let mut line = String::with_capacity(ROOM);
    loop {
        let Event::Key(KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press | KeyEventKind::Repeat,
            ..
        }) = read()?
        else {
            continue;
        };
        let control = modifiers.contains(KeyModifiers::CONTROL);
        // AltGr arrives as Ctrl+Alt on some terminals and types characters.
        let typed = !control || modifiers.contains(KeyModifiers::ALT);
        match code {
            KeyCode::Enter => return Ok(line),
            // A line feed, which is what pasted text and scripts send.
            KeyCode::Char('j') if !typed => return Ok(line),
            KeyCode::Char('c' | 'd') if !typed => return Err(io::ErrorKind::Interrupted.into()),
            KeyCode::Char('u') if !typed => line.clear(),
            KeyCode::Char(c) if typed => line.push(c),
            KeyCode::Backspace => {
                line.pop();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
