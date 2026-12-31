//! The login view: server, user and password, before there is a library.
//!
//! The password stays in a buffer that is wiped when dropped, is drawn as dots
//! and only leaves as a `SecretString`. Nothing here is printable with `Debug`.

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::{
    Frame, Terminal,
    backend::Backend,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Paragraph, Wrap},
};
use rusonic_cli_domain::{Lang, MusicSource, Text, could_not_connect, missing_value};
use secrecy::{SecretString, zeroize::Zeroize};
use tokio::{runtime::Handle, task::JoinHandle};

use crate::{
    IDLE, Input,
    theme::Theme,
    ui::{panel, selected},
};

/// Longest value of a field, in bytes. The room is reserved up front, so that
/// the password is not left behind each time the buffer would have to grow.
const ROOM: usize = 512;
/// How often the screen is redrawn while connecting.
const SPIN: Duration = Duration::from_millis(100);
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];
/// Widest and tallest the box gets; it fits the smallest supported terminal.
const WIDTH: u16 = 56;
const HEIGHT: u16 = 14;
/// Columns taken by the focus marker and the longest label.
const LABEL: u16 = 14;

/// One of the three things asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The server address.
    Server,
    /// The user name.
    Username,
    /// The password.
    Password,
}

/// Why a connection was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The field to correct; `None` if trying again is all there is to do.
    pub field: Option<Field>,
    /// Already in the language of the interface.
    pub message: String,
}

/// What the view starts with.
#[derive(Default)]
pub struct Prompt {
    /// Server address already known, or empty.
    pub server: String,
    /// User name already known, or empty.
    pub username: String,
    /// What went wrong before the view opened.
    pub problem: Option<Refusal>,
}

/// What the user entered. No `Debug`.
pub struct Credentials {
    /// Server address, without surrounding spaces.
    pub server: String,
    /// User name, without surrounding spaces.
    pub username: String,
    /// The password, as typed.
    pub password: SecretString,
}

/// A connection being made.
pub type Attempt =
    Pin<Box<dyn Future<Output = Result<Arc<dyn MusicSource>, Refusal>> + Send + 'static>>;

/// Starts a connection with what was entered.
pub type Connect<'a> = dyn FnMut(Credentials) -> Attempt + 'a;

/// An accepted login.
pub struct Entered {
    /// The checked connection.
    pub source: Arc<dyn MusicSource>,
    /// What was used to make it.
    pub credentials: Credentials,
}

/// The text of a field and where the cursor is, in bytes.
struct Value {
    text: String,
    cursor: usize,
}

impl Value {
    fn new(start: &str) -> Self {
        let mut value = Self {
            text: String::with_capacity(ROOM),
            cursor: 0,
        };
        value.insert(start);
        value
    }

    /// Writes `text` at the cursor, leaving out control characters and
    /// whatever does not fit.
    fn insert(&mut self, text: &str) {
        for c in text.chars().filter(|c| !c.is_control()) {
            if self.text.len() + c.len_utf8() > ROOM {
                break;
            }
            self.text.insert(self.cursor, c);
            self.cursor += c.len_utf8();
        }
    }

    fn before(&self) -> Option<usize> {
        let (start, _) = self.text[..self.cursor].char_indices().next_back()?;
        Some(start)
    }

    fn after(&self) -> Option<usize> {
        let c = self.text[self.cursor..].chars().next()?;
        Some(self.cursor + c.len_utf8())
    }

    fn edit(&mut self, code: KeyCode) {
        match code {
            KeyCode::Left => self.cursor = self.before().unwrap_or(0),
            KeyCode::Right => self.cursor = self.after().unwrap_or(self.cursor),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Backspace => {
                if let Some(start) = self.before() {
                    self.text.remove(start);
                    self.cursor = start;
                }
            }
            KeyCode::Delete if self.after().is_some() => {
                self.text.remove(self.cursor);
            }
            _ => {}
        }
    }

    /// Empties the field and overwrites all it ever held.
    fn wipe(&mut self) {
        self.text.zeroize();
        self.cursor = 0;
    }
}

impl Drop for Value {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// What has the focus, in Tab order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Server,
    Username,
    Password,
    Connect,
    Leave,
}

const ORDER: [Focus; 5] = [
    Focus::Server,
    Focus::Username,
    Focus::Password,
    Focus::Connect,
    Focus::Leave,
];

impl From<Field> for Focus {
    fn from(field: Field) -> Self {
        match field {
            Field::Server => Self::Server,
            Field::Username => Self::Username,
            Field::Password => Self::Password,
        }
    }
}

/// What an event asks of the view.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Submit,
    Cancel,
    Quit,
}

/// Clickable areas of the last frame.
#[derive(Default)]
struct Hits {
    fields: [Rect; 3],
    connect: Rect,
    leave: Rect,
}

struct Form {
    lang: Lang,
    values: [Value; 3],
    focus: Focus,
    error: Option<String>,
    connecting: bool,
}

impl Form {
    fn new(prompt: Prompt, lang: Lang) -> Self {
        let values = [
            Value::new(&prompt.server),
            Value::new(&prompt.username),
            Value::new(""),
        ];
        let mut form = Self {
            lang,
            values,
            focus: Focus::Server,
            error: None,
            connecting: false,
        };
        form.focus = form.first_empty().map_or(Focus::Connect, Focus::from);
        if let Some(problem) = prompt.problem {
            form.refuse(problem);
        }
        form
    }

    fn value(&self, field: Field) -> &Value {
        &self.values[field as usize]
    }

    fn is_empty(&self, field: Field) -> bool {
        let text = &self.value(field).text;
        match field {
            Field::Password => text.is_empty(),
            _ => text.trim().is_empty(),
        }
    }

    fn first_empty(&self) -> Option<Field> {
        [Field::Server, Field::Username, Field::Password]
            .into_iter()
            .find(|&field| self.is_empty(field))
    }

    fn label(&self, field: Field) -> &'static str {
        let text = match field {
            Field::Server => Text::Server,
            Field::Username => Text::UserPrompt,
            Field::Password => Text::Password,
        };
        text.get(self.lang)
    }

    /// The field with the focus, unless a button has it.
    fn focused(&self) -> Option<Field> {
        match self.focus {
            Focus::Server => Some(Field::Server),
            Focus::Username => Some(Field::Username),
            Focus::Password => Some(Field::Password),
            Focus::Connect | Focus::Leave => None,
        }
    }

    fn step(&mut self, by: usize) {
        let at = ORDER.iter().position(|&f| f == self.focus).unwrap_or(0);
        self.focus = ORDER[(at + by) % ORDER.len()];
    }

    /// Shows why it did not work and puts the focus where it can be fixed.
    fn refuse(&mut self, refusal: Refusal) {
        self.connecting = false;
        self.error = Some(refusal.message);
        self.focus = refusal.field.map_or(Focus::Connect, Focus::from);
        // A rejected password is typed again; the rest stays.
        if refusal.field == Some(Field::Password) {
            self.values[Field::Password as usize].wipe();
        }
    }

    /// Submits, unless something is still missing.
    fn submit(&mut self) -> Option<Ask> {
        if let Some(field) = self.first_empty() {
            self.error = Some(missing_value(self.lang, self.label(field)));
            self.focus = field.into();
            return None;
        }
        self.error = None;
        Some(Ask::Submit)
    }

    fn enter(&mut self) -> Option<Ask> {
        match self.focus {
            Focus::Leave => Some(Ask::Quit),
            // From the first two fields, on to what is missing, if anything.
            Focus::Server | Focus::Username => match self.first_empty() {
                Some(field) if Focus::from(field) != self.focus => {
                    self.focus = field.into();
                    None
                }
                _ => self.submit(),
            },
            Focus::Password | Focus::Connect => self.submit(),
        }
    }

    fn key(&mut self, key: KeyEvent) -> Option<Ask> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        // AltGr arrives as Ctrl+Alt on some terminals and types characters.
        let typed = !control || key.modifiers.contains(KeyModifiers::ALT);
        let code = match key.code {
            KeyCode::Char('c' | 'd') if !typed => return Some(Ask::Quit),
            // While connecting there is only giving up.
            KeyCode::Esc if self.connecting => return Some(Ask::Cancel),
            KeyCode::Enter if self.connecting && self.focus == Focus::Leave => {
                return Some(Ask::Cancel);
            }
            _ if self.connecting => return None,
            // A line feed, which is what some terminals send for Enter.
            KeyCode::Char('j') if !typed => KeyCode::Enter,
            KeyCode::Char('h') if !typed => KeyCode::Backspace,
            code => code,
        };
        match code {
            KeyCode::Esc => return Some(Ask::Quit),
            KeyCode::Enter => return self.enter(),
            KeyCode::Tab | KeyCode::Down => self.step(1),
            KeyCode::BackTab | KeyCode::Up => self.step(ORDER.len() - 1),
            KeyCode::Left if self.focus == Focus::Leave => self.focus = Focus::Connect,
            KeyCode::Right if self.focus == Focus::Connect => self.focus = Focus::Leave,
            KeyCode::Char(' ') if self.focused().is_none() => return self.enter(),
            code => {
                let value = &mut self.values[self.focused()? as usize];
                match code {
                    KeyCode::Char('u') if !typed => value.wipe(),
                    KeyCode::Char(c) if typed => {
                        value.insert(c.encode_utf8(&mut [0; 4]));
                    }
                    code => value.edit(code),
                }
            }
        }
        None
    }

    fn click(&mut self, at: Position, hits: &Hits) -> Option<Ask> {
        if hits.leave.contains(at) {
            return Some(if self.connecting {
                Ask::Cancel
            } else {
                Ask::Quit
            });
        }
        if self.connecting {
            return None;
        }
        if hits.connect.contains(at) {
            self.focus = Focus::Connect;
            return self.submit();
        }
        if let Some(field) = [Field::Server, Field::Username, Field::Password]
            .into_iter()
            .find(|&f| hits.fields[f as usize].contains(at))
        {
            self.focus = field.into();
        }
        None
    }

    fn event(&mut self, event: Event, hits: &Hits) -> Option<Ask> {
        match event {
            Event::Key(key) => self.key(key),
            Event::Paste(mut text) => {
                if let Some(field) = self.focused().filter(|_| !self.connecting) {
                    self.values[field as usize].insert(&text);
                }
                text.zeroize();
                None
            }
            Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) => {
                self.click(Position::new(m.column, m.row), hits)
            }
            _ => None,
        }
    }

    /// What was entered, ready to be used.
    fn credentials(&self) -> Credentials {
        let trimmed = |f| self.value(f).text.trim().to_owned();
        Credentials {
            server: trimmed(Field::Server),
            username: trimmed(Field::Username),
            // Copied from a `&str`, so no spare capacity is moved around.
            password: SecretString::from(self.value(Field::Password).text.as_str()),
        }
    }
}

/// The part of a field to show and the column of the cursor in it, so that the
/// cursor is always in sight.
fn window(value: &Value, masked: bool, width: u16) -> (String, u16) {
    let shown = |text: &str| {
        if masked {
            "•".repeat(text.chars().count())
        } else {
            text.to_owned()
        }
    };
    let (before, after) = value.text.split_at(value.cursor);
    let (mut before, after) = (shown(before), shown(after));
    while !before.is_empty() && Line::raw(before.as_str()).width() >= usize::from(width) {
        before.remove(0);
    }
    let column = Line::raw(before.as_str()).width() as u16;
    before.push_str(&after);
    (before, column)
}

fn centred(area: Rect, width: u16, height: u16) -> Rect {
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn draw(f: &mut Frame, form: &Form, theme: Theme, spin: usize) -> Hits {
    let mut hits = Hits::default();
    let lang = form.lang;
    let area = f.area();
    f.render_widget(
        Block::new().style(Style::new().bg(theme.bg).fg(theme.fg)),
        area,
    );
    if area.width < 60 || area.height < 15 {
        let small = Paragraph::new(Text::TooSmall.get(lang))
            .wrap(Wrap { trim: true })
            .centered();
        f.render_widget(small, area);
        return hits;
    }
    let accent = theme.accent;
    let popup = centred(area, WIDTH.min(area.width - 4), HEIGHT);
    let title = format!("rusonic-cli · {}", Text::LoginTitle.get(lang));
    let inner = panel(f, popup, title, true, accent, theme);
    let line = |y: u16| Rect {
        x: inner.x + 1,
        y: inner.y + y,
        width: inner.width - 2,
        height: 1,
    };

    for (n, field) in [Field::Server, Field::Username, Field::Password]
        .into_iter()
        .enumerate()
    {
        let row = line(1 + 2 * n as u16);
        hits.fields[n] = row;
        let focused = form.focused() == Some(field) && !form.connecting;
        let marker = if focused { "▸" } else { " " };
        let mut style = Style::new().fg(if focused { accent } else { theme.dim });
        if focused {
            style = style.add_modifier(Modifier::BOLD);
        }
        let label = format!("{marker} {}", form.label(field));
        f.render_widget(Paragraph::new(label).style(style), row);
        let input = Rect {
            x: row.x + LABEL,
            width: row.width - LABEL,
            ..row
        };
        let (mut shown, column) = window(form.value(field), field == Field::Password, input.width);
        let mut style = Style::new().bg(theme.panel).fg(theme.fg);
        if shown.is_empty() && field == Field::Server {
            shown = "https://…".into();
            style = style.fg(theme.dim);
        }
        f.render_widget(Paragraph::new(shown).style(style), input);
        if focused {
            f.set_cursor_position((input.x + column, input.y));
        }
    }

    let connect = Text::ConnectButton.get(lang);
    let leave = if form.connecting {
        Text::ScanNo.get(lang)
    } else {
        Text::LeaveButton.get(lang)
    };
    let row = line(7);
    let [wide, narrow] = [connect, leave].map(|s| Line::raw(s).width() as u16);
    let start = row.x + row.width.saturating_sub(wide + narrow + 3) / 2;
    hits.connect = Rect {
        x: start,
        width: wide,
        ..row
    };
    hits.leave = Rect {
        x: start + wide + 3,
        width: narrow,
        ..row
    };
    let button = |focused: bool| {
        if focused {
            selected(true, accent, theme)
        } else {
            Style::new().fg(theme.fg)
        }
    };
    let connect_style = if form.connecting {
        Style::new().fg(theme.dim)
    } else {
        button(form.focus == Focus::Connect)
    };
    f.render_widget(Paragraph::new(connect).style(connect_style), hits.connect);
    let leaving = form.connecting || form.focus == Focus::Leave;
    f.render_widget(Paragraph::new(leave).style(button(leaving)), hits.leave);

    let (message, colour) = if form.connecting {
        let frame = SPINNER[spin % SPINNER.len()];
        (format!("{frame} {}", Text::Connecting.get(lang)), accent)
    } else if let Some(error) = &form.error {
        (format!("✖ {error}"), theme.error)
    } else {
        (Text::LoginHint.get(lang).to_owned(), theme.dim)
    };
    let message = Paragraph::new(message)
        .style(Style::new().fg(colour))
        .wrap(Wrap { trim: true })
        .centered();
    f.render_widget(
        message,
        Rect {
            height: 3,
            ..line(9)
        },
    );
    hits
}

type Outcome = Result<Arc<dyn MusicSource>, Refusal>;

/// The connection under way. Dropping it gives it up.
struct Pending {
    answer: Receiver<Outcome>,
    task: JoinHandle<()>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// How the view ended.
pub(crate) enum End {
    Entered(Entered),
    Left,
}

/// The view and what it has under way.
pub(crate) struct View<'a> {
    form: Form,
    theme: Theme,
    runtime: Handle,
    connect: &'a mut Connect<'a>,
    pending: Option<Pending>,
    hits: Hits,
    started: Option<Instant>,
}

impl<'a> View<'a> {
    pub(crate) fn new(
        prompt: Prompt,
        lang: Lang,
        theme: Theme,
        runtime: Handle,
        connect: &'a mut Connect<'a>,
    ) -> Self {
        Self {
            form: Form::new(prompt, lang),
            theme,
            runtime,
            connect,
            pending: None,
            hits: Hits::default(),
            started: None,
        }
    }

    fn start(&mut self) {
        let attempt = (self.connect)(self.form.credentials());
        let (sender, answer) = mpsc::channel();
        let task = self.runtime.spawn(async move {
            let _ = sender.send(attempt.await);
        });
        self.pending = Some(Pending { answer, task });
        self.form.connecting = true;
        self.form.focus = Focus::Leave;
    }

    /// The connection, once it is made.
    fn answered(&mut self) -> Option<Entered> {
        let outcome = match self.pending.as_ref()?.answer.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return None,
            // The task died without an answer.
            Err(TryRecvError::Disconnected) => Err(Refusal {
                field: None,
                message: could_not_connect(self.form.lang, "?"),
            }),
        };
        self.pending = None;
        match outcome {
            Ok(source) => Some(Entered {
                source,
                credentials: self.form.credentials(),
            }),
            Err(refusal) => {
                self.form.refuse(refusal);
                None
            }
        }
    }

    /// One turn: take in the answer, draw, wait for input.
    pub(crate) fn turn<B: Backend>(
        &mut self,
        terminal: &mut Terminal<B>,
        input: &mut impl Input,
    ) -> io::Result<Option<End>>
    where
        B::Error: Send + Sync + 'static,
    {
        if let Some(entered) = self.answered() {
            return Ok(Some(End::Entered(entered)));
        }
        let started = *self.started.get_or_insert_with(|| input.now());
        let elapsed = input.now().saturating_duration_since(started);
        let spin = (elapsed.as_millis() / SPIN.as_millis()) as usize;
        terminal
            .draw(|f| self.hits = draw(f, &self.form, self.theme, spin))
            .map_err(io::Error::other)?;
        let mut waiting = input.poll(if self.pending.is_some() { SPIN } else { IDLE })?;
        while waiting {
            match self.form.event(input.read()?, &self.hits) {
                Some(Ask::Quit) => return Ok(Some(End::Left)),
                Some(Ask::Submit) => self.start(),
                Some(Ask::Cancel) => {
                    self.pending = None;
                    self.form.connecting = false;
                    self.form.focus = Focus::Connect;
                }
                None => {}
            }
            waiting = input.poll(Duration::ZERO)?;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
