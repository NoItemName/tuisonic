use std::{collections::VecDeque, sync::Mutex};

use crossterm::event::MouseEvent;
use ratatui::{backend::TestBackend, style::Color};
use rusonic_cli_domain::SourceError;
use secrecy::ExposeSecret;
use tokio::sync::oneshot;

use super::*;
use crate::{
    tests::{Library, Script, Ui, row_text},
    theme::{LATTE, MOCHA},
};

const SECRET: &str = "sesame-open";

/// What the next attempt answers with.
enum Answer {
    Accept,
    Refuse(Option<Field>, &'static str),
    /// Waits to be told.
    Wait(oneshot::Receiver<()>),
    Panic,
}

/// What each attempt was made with.
type Tried = Arc<Mutex<Vec<(String, String, String)>>>;

struct Server {
    answers: Arc<Mutex<VecDeque<Answer>>>,
    tried: Tried,
    runtime: tokio::runtime::Runtime,
    library: Arc<Library>,
}

impl Server {
    fn new(answers: impl IntoIterator<Item = Answer>) -> Self {
        Self {
            answers: Arc::new(Mutex::new(answers.into_iter().collect())),
            tried: Tried::default(),
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .build()
                .unwrap(),
            library: Ui::unstarted(60, 15).library.clone(),
        }
    }

    fn connect(&self) -> impl FnMut(Credentials) -> Attempt + use<> {
        let answers = Arc::clone(&self.answers);
        let tried = Arc::clone(&self.tried);
        let library = Arc::clone(&self.library);
        move |c: Credentials| {
            tried.lock().unwrap().push((
                c.server,
                c.username,
                c.password.expose_secret().to_owned(),
            ));
            let answer = answers.lock().unwrap().pop_front().expect("unexpected try");
            let source = Arc::clone(&library) as Arc<dyn MusicSource>;
            Box::pin(async move {
                match answer {
                    Answer::Accept => Ok(source),
                    Answer::Refuse(field, message) => Err(Refusal {
                        field,
                        message: message.to_owned(),
                    }),
                    Answer::Wait(go) => {
                        let _ = go.await;
                        Ok(source)
                    }
                    Answer::Panic => panic!("broken on purpose"),
                }
            })
        }
    }

    fn tried(&self) -> Vec<(String, String, String)> {
        self.tried.lock().unwrap().clone()
    }
}

struct Bench<'a> {
    view: View<'a>,
    terminal: Terminal<TestBackend>,
    script: Script,
    end: Option<End>,
}

impl<'a> Bench<'a> {
    fn sized(
        server: &Server,
        connect: &'a mut Connect<'a>,
        prompt: Prompt,
        lang: Lang,
        (width, height): (u16, u16),
    ) -> Self {
        let view = View::new(
            prompt,
            lang,
            MOCHA,
            server.runtime.handle().clone(),
            connect,
        );
        let mut bench = Self {
            view,
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            script: Script {
                now: Instant::now(),
                events: VecDeque::new(),
            },
            end: None,
        };
        bench.turn();
        bench
    }

    fn new(server: &Server, connect: &'a mut Connect<'a>, prompt: Prompt) -> Self {
        Self::sized(server, connect, prompt, Lang::Es, (80, 24))
    }

    fn turn(&mut self) {
        let end = self
            .view
            .turn(&mut self.terminal, &mut self.script)
            .unwrap();
        self.end = self.end.take().or(end);
    }

    fn send(&mut self, event: Event) {
        self.script.events.push_back(event);
        self.turn();
        if self.end.is_none() {
            self.turn();
        }
    }

    fn press(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.send(Event::Key(KeyEvent::new(code, modifiers)));
    }

    fn key(&mut self, code: KeyCode) {
        self.press(code, KeyModifiers::NONE);
    }

    fn typed(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c));
        }
    }

    fn click(&mut self, area: Rect) {
        self.send(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: area.x + 1,
            row: area.y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    /// Waits for the answer of the attempt under way.
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.view.pending.is_some() && self.end.is_none() {
            assert!(Instant::now() < deadline, "no answer");
            std::thread::sleep(Duration::from_millis(1));
            self.turn();
        }
        if self.end.is_none() {
            self.turn();
        }
    }

    fn screen(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| row_text(buffer, y, 0, buffer.area.width) + "\n")
            .collect()
    }

    fn text(&self, field: Field) -> &str {
        &self.view.form.value(field).text
    }

    fn entered(&self) -> &Entered {
        match &self.end {
            Some(End::Entered(entered)) => entered,
            _ => panic!("not entered:\n{}", self.screen()),
        }
    }

    fn left(&self) -> bool {
        matches!(self.end, Some(End::Left))
    }
}

fn known() -> Prompt {
    Prompt {
        server: "https://music.example.com".into(),
        username: "ana".into(),
        problem: None,
    }
}

#[test]
fn the_view_fits_every_supported_size_in_both_languages() {
    let server = Server::new([]);
    for size in [(60, 15), (80, 24), (140, 40)] {
        for (lang, words) in [
            (
                Lang::Es,
                [
                    "Conectar al servidor",
                    "Servidor",
                    "Usuario",
                    "Contraseña",
                    "[ Conectar ]",
                    "[ Salir (Esc) ]",
                    "Enter conecta",
                ],
            ),
            (
                Lang::En,
                [
                    "Connect to the server",
                    "Server",
                    "Username",
                    "Password",
                    "[ Connect ]",
                    "[ Quit (Esc) ]",
                    "Enter connects",
                ],
            ),
        ] {
            let mut connect = server.connect();
            let mut bench = Bench::sized(&server, &mut connect, Prompt::default(), lang, size);
            let screen = bench.screen();
            for word in words {
                assert!(screen.contains(word), "{size:?} {word}:\n{screen}");
            }
            assert!(screen.contains("https://…"));
            for corner in ['╭', '╮', '╰', '╯'] {
                assert_eq!(screen.matches(corner).count(), 1, "{screen}");
            }
            let at = bench.terminal.get_cursor_position().unwrap();
            assert_eq!(at.y, bench.view.hits.fields[0].y);
        }
    }
}

#[test]
fn a_tiny_terminal_says_so_and_can_still_be_left() {
    let server = Server::new([]);
    let mut connect = server.connect();
    let mut bench = Bench::sized(&server, &mut connect, known(), Lang::Es, (50, 12));
    assert!(bench.screen().contains("Terminal muy chica"));
    bench.send(Event::Resize(50, 12));
    bench.key(KeyCode::Esc);
    assert!(bench.left());
}

#[test]
fn tab_and_arrows_go_round_and_the_keys_edit_the_field() {
    let server = Server::new([]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, Prompt::default());
    bench.typed("http://hqj");
    bench.key(KeyCode::Tab);
    bench.typed("aa");
    bench.key(KeyCode::Down);
    bench.typed("x");
    bench.key(KeyCode::Up);
    bench.key(KeyCode::Left);
    bench.typed("n");
    assert_eq!(bench.text(Field::Username), "ana");
    bench.press(KeyCode::BackTab, KeyModifiers::SHIFT);
    assert_eq!(bench.view.form.focused(), Some(Field::Server));
    bench.key(KeyCode::Home);
    bench.key(KeyCode::Delete);
    bench.typed("H");
    bench.key(KeyCode::End);
    bench.key(KeyCode::Backspace);
    bench.press(KeyCode::Char('h'), KeyModifiers::CONTROL);
    bench.key(KeyCode::Right);
    bench.key(KeyCode::Delete);
    assert_eq!(bench.text(Field::Server), "Http://h");
    // AltGr types; a release and a function key do nothing.
    bench.press(
        KeyCode::Char('@'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    );
    bench.send(Event::Key(KeyEvent::new_with_kind(
        KeyCode::Char('z'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    )));
    bench.key(KeyCode::F(1));
    bench.send(Event::FocusLost);
    assert_eq!(bench.text(Field::Server), "Http://h@");
    bench.press(KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert_eq!(bench.text(Field::Server), "");
    // Round the other way: the two buttons, and the arrows between them.
    bench.key(KeyCode::Up);
    assert!(bench.view.form.focus == Focus::Leave);
    bench.typed("x");
    bench.key(KeyCode::Left);
    assert!(bench.view.form.focus == Focus::Connect);
    bench.key(KeyCode::Right);
    assert!(bench.view.form.focus == Focus::Leave);
    bench.key(KeyCode::Tab);
    assert_eq!(bench.view.form.focused(), Some(Field::Server));
    assert!(server.tried().is_empty());
}

#[test]
fn the_password_is_drawn_as_dots_and_enter_connects() {
    let server = Server::new([Answer::Accept]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, Prompt::default());
    bench.typed("  https://music.example.com ");
    bench.key(KeyCode::Enter);
    bench.typed(" ana ");
    bench.key(KeyCode::Enter);
    assert_eq!(bench.view.form.focused(), Some(Field::Password));
    bench.typed(SECRET);
    let screen = bench.screen();
    assert!(screen.contains(&"•".repeat(SECRET.len())), "{screen}");
    assert!(!screen.contains("sesame"), "{screen}");
    assert!(!format!("{:?}", bench.terminal.backend().buffer()).contains("sesame"));
    bench.press(KeyCode::Char('j'), KeyModifiers::CONTROL);
    bench.settle();
    let entered = bench.entered();
    assert_eq!(entered.credentials.server, "https://music.example.com");
    assert_eq!(entered.credentials.username, "ana");
    assert_eq!(entered.credentials.password.expose_secret(), SECRET);
    assert_eq!(
        server.tried(),
        [(
            "https://music.example.com".into(),
            "ana".into(),
            SECRET.into()
        )]
    );
}

#[test]
fn enter_goes_to_what_is_missing_and_says_what_it_is() {
    let server = Server::new([]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, Prompt::default());
    bench.key(KeyCode::Enter);
    assert!(bench.screen().contains("Servidor: falta el dato"));
    bench.typed("https://m");
    bench.key(KeyCode::Tab);
    bench.key(KeyCode::Tab);
    bench.key(KeyCode::Enter);
    assert!(bench.screen().contains("Usuario: falta el dato"));
    assert_eq!(bench.view.form.focused(), Some(Field::Username));
    bench.typed("ana");
    // From the user name, Enter moves on to the empty password.
    bench.key(KeyCode::Enter);
    assert_eq!(bench.view.form.focused(), Some(Field::Password));
    bench.key(KeyCode::Enter);
    assert!(bench.screen().contains("Contraseña: falta el dato"));
    assert!(server.tried().is_empty());
}

#[test]
fn a_known_account_starts_on_the_password_and_shows_the_problem() {
    let server = Server::new([]);
    let mut connect = server.connect();
    let bench = Bench::new(&server, &mut connect, known());
    assert_eq!(bench.view.form.focused(), Some(Field::Password));
    let screen = bench.screen();
    assert!(screen.contains("https://music.example.com") && screen.contains("ana"));

    let mut connect = server.connect();
    let rejected = Prompt {
        problem: Some(Refusal {
            field: Some(Field::Password),
            message: "usuario o contraseña incorrectos".into(),
        }),
        ..known()
    };
    let bench = Bench::new(&server, &mut connect, rejected);
    assert!(
        bench
            .screen()
            .contains("✖ usuario o contraseña incorrectos")
    );
}

#[test]
fn a_refusal_keeps_what_can_be_kept_and_retrying_is_one_key() {
    let server = Server::new([
        Answer::Refuse(Some(Field::Server), "la dirección no es válida"),
        Answer::Refuse(None, "no se pudo conectar: sin red"),
        Answer::Refuse(Some(Field::Password), "credenciales rechazadas"),
        Answer::Accept,
    ]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, known());
    bench.typed("bad");
    bench.key(KeyCode::Enter);
    bench.settle();
    assert!(bench.screen().contains("✖ la dirección no es válida"));
    assert_eq!(bench.view.form.focused(), Some(Field::Server));
    assert_eq!(bench.text(Field::Password), "bad");

    bench.key(KeyCode::Enter);
    bench.settle();
    assert!(bench.screen().contains("sin red"));
    assert!(bench.view.form.focus == Focus::Connect);
    assert_eq!(bench.text(Field::Password), "bad");

    bench.key(KeyCode::Enter);
    bench.settle();
    assert!(bench.screen().contains("credenciales rechazadas"));
    assert_eq!(bench.view.form.focused(), Some(Field::Password));
    assert_eq!(bench.text(Field::Password), "");
    assert_eq!(bench.text(Field::Server), "https://music.example.com");
    assert_eq!(bench.text(Field::Username), "ana");

    bench.typed(SECRET);
    bench.key(KeyCode::Enter);
    bench.settle();
    assert_eq!(bench.entered().credentials.password.expose_secret(), SECRET);
    assert_eq!(server.tried().len(), 4);
}

#[test]
fn connecting_keeps_drawing_and_can_be_cancelled() {
    let (go, wait) = oneshot::channel();
    let (later, again) = oneshot::channel();
    let server = Server::new([Answer::Wait(wait), Answer::Wait(again), Answer::Accept]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, known());
    bench.typed(SECRET);
    bench.key(KeyCode::Enter);
    let screen = bench.screen();
    assert!(screen.contains("Conectando…") && screen.contains("[ Cancelar (Esc) ]"));
    assert!(bench.view.hits.leave.width > 0);
    // The spinner moves while nothing arrives.
    bench.turn();
    let before = bench.screen();
    bench.turn();
    assert_ne!(before, bench.screen());
    // Nothing can be changed or sent twice meanwhile.
    bench.typed("zz");
    bench.send(Event::Paste("zz".into()));
    bench.key(KeyCode::Tab);
    bench.click(bench.view.hits.connect);
    bench.click(bench.view.hits.fields[0]);
    assert_eq!(bench.text(Field::Password), SECRET);
    assert_eq!(server.tried().len(), 1);

    bench.key(KeyCode::Esc);
    assert!(bench.end.is_none() && bench.view.pending.is_none());
    assert!(bench.screen().contains("[ Salir (Esc) ]"));
    // The abandoned attempt cannot get in.
    let _ = go.send(());
    std::thread::sleep(Duration::from_millis(20));
    bench.turn();
    assert!(bench.end.is_none());

    // Cancelling with the mouse, and with Enter on the button.
    bench.key(KeyCode::Enter);
    bench.click(bench.view.hits.leave);
    assert!(bench.view.pending.is_none());
    drop(later);
    bench.key(KeyCode::Enter);
    bench.settle();
    assert_eq!(bench.entered().credentials.password.expose_secret(), SECRET);
}

#[test]
fn enter_on_the_cancel_button_and_control_c_stop_an_attempt() {
    let (_go, wait) = oneshot::channel();
    let (_later, again) = oneshot::channel();
    let server = Server::new([Answer::Wait(wait), Answer::Wait(again)]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, known());
    bench.typed("x");
    bench.key(KeyCode::Enter);
    bench.key(KeyCode::Enter);
    assert!(bench.view.pending.is_none() && bench.end.is_none());
    bench.key(KeyCode::Enter);
    bench.press(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(bench.left());
}

#[test]
fn an_attempt_that_dies_is_reported() {
    let server = Server::new([Answer::Panic]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, known());
    bench.typed("x");
    bench.key(KeyCode::Enter);
    bench.settle();
    assert!(bench.screen().contains("no se pudo conectar: ?"));
    assert!(bench.view.form.focus == Focus::Connect);
}

#[test]
fn the_mouse_picks_fields_and_presses_buttons() {
    let server = Server::new([Answer::Accept]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, Prompt::default());
    for field in [Field::Password, Field::Username, Field::Server] {
        bench.click(bench.view.hits.fields[field as usize]);
        assert_eq!(bench.view.form.focused(), Some(field));
    }
    bench.click(Rect::new(0, 0, 1, 1));
    bench.send(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(bench.view.form.focused(), Some(Field::Server));
    bench.click(bench.view.hits.connect);
    assert!(bench.screen().contains("falta el dato"));
    bench.typed("https://m");
    bench.click(bench.view.hits.fields[1]);
    bench.typed("ana");
    bench.click(bench.view.hits.fields[2]);
    bench.typed("x");
    bench.click(bench.view.hits.connect);
    bench.settle();
    bench.entered();

    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, known());
    bench.click(bench.view.hits.leave);
    assert!(bench.left());
}

#[test]
fn leaving_is_escape_control_d_or_its_button() {
    let server = Server::new([]);
    for keys in [
        vec![(KeyCode::Esc, KeyModifiers::NONE)],
        vec![(KeyCode::Char('d'), KeyModifiers::CONTROL)],
        vec![
            (KeyCode::BackTab, KeyModifiers::SHIFT),
            (KeyCode::BackTab, KeyModifiers::SHIFT),
            (KeyCode::BackTab, KeyModifiers::SHIFT),
            (KeyCode::Enter, KeyModifiers::NONE),
        ],
        vec![
            (KeyCode::Tab, KeyModifiers::NONE),
            (KeyCode::Tab, KeyModifiers::NONE),
            (KeyCode::Char(' '), KeyModifiers::NONE),
        ],
    ] {
        let mut connect = server.connect();
        let mut bench = Bench::new(&server, &mut connect, known());
        for (code, modifiers) in keys {
            bench.press(code, modifiers);
        }
        assert!(bench.left(), "{}", bench.screen());
    }
}

#[test]
fn pasted_text_goes_into_the_field_without_submitting() {
    let server = Server::new([]);
    let mut connect = server.connect();
    let mut bench = Bench::new(&server, &mut connect, known());
    bench.send(Event::Paste(format!("{SECRET}\r\n\t")));
    assert_eq!(bench.text(Field::Password), SECRET);
    assert!(bench.view.pending.is_none());
    assert!(!bench.screen().contains("sesame"));
    bench.key(KeyCode::Tab);
    bench.send(Event::Paste("lost".into()));
    assert_eq!(bench.text(Field::Password), SECRET);
}

#[test]
fn long_values_scroll_and_never_outgrow_their_buffer() {
    let server = Server::new([]);
    let mut connect = server.connect();
    let mut bench = Bench::sized(&server, &mut connect, Prompt::default(), Lang::Es, (60, 15));
    let long = format!("https://{}END", "a".repeat(100));
    bench.send(Event::Paste(long));
    assert!(bench.screen().contains("aaaEND"));
    let field = bench.view.hits.fields[0];
    let cursor = bench.terminal.get_cursor_position().unwrap();
    assert_eq!(cursor.x, field.right() - 1);
    bench.key(KeyCode::Home);
    assert!(bench.screen().contains("https://aaa"));

    bench.key(KeyCode::Tab);
    bench.send(Event::Paste("日本".repeat(40)));
    assert!(bench.screen().contains("日 本") || bench.screen().contains("日本"));

    bench.key(KeyCode::Tab);
    let room = bench.view.form.values[2].text.capacity();
    bench.send(Event::Paste("p".repeat(2 * ROOM)));
    let password = &bench.view.form.values[2].text;
    assert_eq!((password.len(), password.capacity()), (ROOM, room));
    bench.view.form.values[2].wipe();
    assert_eq!(bench.text(Field::Password), "");
}

#[test]
fn the_colours_are_those_of_the_theme() {
    let server = Server::new([]);
    let mut connect = server.connect();
    let view = View::new(
        known(),
        Lang::Es,
        LATTE,
        server.runtime.handle().clone(),
        &mut connect,
    );
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|f| {
            draw(f, &view.form, view.theme, 0);
        })
        .unwrap();
    let corner = &terminal.backend().buffer()[(0, 0)];
    assert_eq!(corner.bg, LATTE.bg);
    assert_ne!(corner.bg, Color::Reset);
}

#[test]
fn a_refusal_of_the_source_keeps_its_text() {
    // What the binary builds from a `SourceError` is shown as it is.
    let message = SourceError::Auth.message(Lang::En);
    let server = Server::new([]);
    let mut connect = server.connect();
    let prompt = Prompt {
        problem: Some(Refusal {
            field: None,
            message: message.clone(),
        }),
        ..known()
    };
    let bench = Bench::sized(&server, &mut connect, prompt, Lang::En, (60, 15));
    assert!(bench.screen().contains(&message));
}
