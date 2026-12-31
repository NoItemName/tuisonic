use std::cell::RefCell;
use std::io::Cursor;

use secrecy::ExposeSecret;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

const SECRET: &str = "sesame-open";

#[derive(Default)]
struct Fake {
    config: Config,
    saved: RefCell<Option<Config>>,
    password: Option<&'static str>,
    no_keyring: bool,
    stored: RefCell<Vec<(Server, String)>>,
    forgotten: RefCell<Vec<Server>>,
}

fn keyring_error() -> ConfigError {
    ConfigError::UnknownKey("keyring".to_owned())
}

impl Profile for Fake {
    fn load(&self) -> Result<Config, ConfigError> {
        Ok(self.config.clone())
    }

    fn save(&self, config: &Config) -> Result<(), ConfigError> {
        *self.saved.borrow_mut() = Some(config.clone());
        Ok(())
    }

    fn path(&self) -> Result<PathBuf, ConfigError> {
        Ok(PathBuf::from("/fake/config.toml"))
    }

    fn server(&self, config: &Config) -> Option<Server> {
        config.server.clone()
    }

    fn find_password(&self, _: &Server) -> Result<Option<SecretString>, ConfigError> {
        Ok(self.password.map(SecretString::from))
    }

    fn store_password(&self, server: &Server, password: &SecretString) -> Result<(), ConfigError> {
        if self.no_keyring {
            return Err(keyring_error());
        }
        let password = password.expose_secret().to_owned();
        self.stored.borrow_mut().push((server.clone(), password));
        Ok(())
    }

    fn forget_password(&self, server: &Server) -> Result<(), ConfigError> {
        if self.no_keyring {
            return Err(keyring_error());
        }
        self.forgotten.borrow_mut().push(server.clone());
        Ok(())
    }
}

struct Run {
    result: Result<()>,
    output: String,
    prompts: Vec<String>,
}

/// Runs `action` with `typed` on the keyboard and `SECRET` as typed password.
fn run(typed: &str, action: impl FnOnce(&mut Console<'_>) -> Result<()>) -> Run {
    let mut input = Cursor::new(typed.as_bytes().to_vec());
    let mut output = Vec::new();
    let mut prompts = Vec::new();
    let result = action(&mut Console {
        lang: Lang::Es,
        input: &mut input,
        output: &mut output,
        password: &mut |prompt| {
            prompts.push(prompt.to_owned());
            Ok(SecretString::from(SECRET))
        },
    });
    Run {
        result,
        output: String::from_utf8(output).unwrap(),
        prompts,
    }
}

fn message(run: &Run) -> String {
    format!("{:?}", run.result.as_ref().unwrap_err())
}

fn server_answering(runtime: &Runtime, body: &str) -> MockServer {
    runtime.block_on(async {
        let server = MockServer::start().await;
        let response = ResponseTemplate::new(200).set_body_raw(body, "application/json");
        Mock::given(path("/rest/ping"))
            .respond_with(response)
            .mount(&server)
            .await;
        server
    })
}

fn accepting(runtime: &Runtime) -> MockServer {
    server_answering(runtime, r#"{"subsonic-response":{"status":"ok"}}"#)
}

fn configured(url: &str) -> Fake {
    Fake {
        config: Config {
            language: None,
            browse: None,
            server: Some(Server {
                url: url.to_owned(),
                username: "ana".to_owned(),
                password_command: Some(vec!["pass".to_owned()]),
            }),
            playback: None,
            ..Config::default()
        },
        ..Fake::default()
    }
}

fn do_login(profile: &Fake, runtime: &Runtime, typed: &str) -> Run {
    run(typed, |console| login(profile, console, runtime).map(drop))
}

#[test]
fn a_successful_login_stores_the_password_only_in_the_keyring() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let profile = Fake::default();

    let run = do_login(&profile, &runtime, &format!("  {}  \nana\n", server.uri()));

    run.result.unwrap();
    assert!(run.output.contains("Servidor (https://…): "));
    assert!(run.output.ends_with("Conectado.\n"), "{}", run.output);
    assert_eq!(run.prompts, ["Contraseña de ana: "]);
    let saved = profile.saved.borrow().clone().unwrap();
    let expected = Server {
        url: server.uri(),
        username: "ana".to_owned(),
        password_command: None,
    };
    assert_eq!(saved.server, Some(expected.clone()));
    assert_eq!(*profile.stored.borrow(), [(expected, SECRET.to_owned())]);
    assert!(!format!("{saved:?}{}", run.output).contains(SECRET));
}

#[test]
fn empty_answers_keep_the_current_server_and_its_password_command() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let profile = configured(&server.uri());

    let run = do_login(&profile, &runtime, "\n\n");

    run.result.unwrap();
    assert!(run.output.contains(&format!("[{}]: ", server.uri())));
    assert!(run.output.contains("Usuario [ana]: "));
    assert_eq!(*profile.saved.borrow(), Some(profile.config.clone()));
}

#[test]
fn another_account_drops_the_password_command() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let profile = configured(&server.uri());

    do_login(&profile, &runtime, "\nbea\n").result.unwrap();

    let saved = profile.saved.borrow().clone().unwrap().server.unwrap();
    assert_eq!(saved.username, "bea");
    assert_eq!(saved.password_command, None);
}

#[test]
fn without_a_keyring_login_still_saves_and_explains() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let profile = Fake {
        no_keyring: true,
        ..Fake::default()
    };

    let run = do_login(&profile, &runtime, &format!("{}\nana\n", server.uri()));

    run.result.unwrap();
    assert!(run.output.contains("No hay un llavero disponible"));
    assert!(run.output.contains("password_command en /fake/config.toml"));
    assert!(!run.output.contains(SECRET));
    assert!(profile.saved.borrow().is_some());
}

#[test]
fn a_failed_login_saves_nothing() {
    let runtime = Runtime::new().unwrap();
    let wrong = server_answering(
        &runtime,
        r#"{"subsonic-response":{"status":"failed","error":{"code":40}}}"#,
    );
    let broken = server_answering(&runtime, "not json");
    for (url, expected) in [
        (wrong.uri(), "usuario o contraseña incorrectos"),
        (broken.uri(), "no se pudo conectar: "),
        (
            "http://127.0.0.1:1".to_owned(),
            "no se pudo conectar: error de red: no se pudo conectar",
        ),
        (
            "nonsense".to_owned(),
            "la dirección del servidor no es válida",
        ),
    ] {
        let profile = Fake::default();
        let run = do_login(&profile, &runtime, &format!("{url}\nana\n"));
        // What the user reads, not the error's `Debug` form.
        let message = crate::error::report(run.result.as_ref().unwrap_err().as_ref(), Lang::Es);
        assert!(message.contains(expected), "{url}: {message}");
        assert!(!message.contains(SECRET));
        assert!(!run.output.contains("Conectado"));
        assert!(profile.saved.borrow().is_none());
        assert!(profile.stored.borrow().is_empty());
    }
}

#[test]
fn a_missing_answer_stops_before_the_password() {
    let runtime = Runtime::new().unwrap();
    for (typed, expected) in [
        ("\n", "Servidor (https://…): falta el dato"),
        ("http://127.0.0.1:1\n", "Usuario: falta el dato"),
    ] {
        let run = do_login(&Fake::default(), &runtime, typed);
        assert!(message(&run).contains(expected));
        assert!(run.prompts.is_empty());
    }
}

fn do_open(profile: &Fake, runtime: &Runtime, typed: &str) -> Run {
    run(typed, |console| open(profile, console, runtime).map(drop))
}

#[test]
fn a_known_server_and_password_open_without_asking() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let profile = Fake {
        password: Some("sesame"),
        ..configured(&server.uri())
    };

    let run = do_open(&profile, &runtime, "");

    run.result.unwrap();
    assert!(run.prompts.is_empty());
    assert!(run.output.is_empty());
    assert!(profile.saved.borrow().is_none());
}

#[test]
fn a_known_server_without_password_asks_for_it_and_stores_nothing() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let profile = configured(&server.uri());

    let run = do_open(&profile, &runtime, "");

    run.result.unwrap();
    assert_eq!(run.prompts, ["Contraseña de ana: "]);
    assert!(profile.stored.borrow().is_empty());
}

#[test]
fn opening_without_a_server_is_a_login() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let profile = Fake::default();

    do_open(&profile, &runtime, &format!("{}\nana\n", server.uri()))
        .result
        .unwrap();

    assert!(profile.saved.borrow().is_some());
}

#[test]
fn the_flag_beats_the_configuration_which_beats_the_locale() {
    let spanish = |name: &str| (name == "LANG").then(|| "es_AR.UTF-8".to_owned());
    assert_eq!(language(None, None, spanish), Lang::Es);
    assert_eq!(language(None, Some(Lang::En), spanish), Lang::En);
    assert_eq!(language(Some(Lang::Es), Some(Lang::En), spanish), Lang::Es);
    assert_eq!(language(None, None, |_| None), Lang::En);
}

#[test]
fn logout_speaks_the_language_of_the_console() {
    let profile = configured("https://music.example.com");
    let done = run("", |console| {
        console.lang = Lang::En;
        logout(&profile, console)
    });
    done.result.unwrap();
    assert_eq!(done.output, "Password forgotten.\n");
}

#[test]
fn logout_forgets_the_password_of_the_configured_server() {
    let profile = configured("https://music.example.com");
    let done = run("", |console| logout(&profile, console));
    done.result.unwrap();
    assert_eq!(done.output, "Contraseña olvidada.\n");
    assert_eq!(
        profile.forgotten.borrow().first(),
        profile.config.server.as_ref()
    );

    let empty = Fake::default();
    let failed = run("", |console| logout(&empty, console));
    assert!(message(&failed).contains("no hay ningún servidor configurado"));

    let broken = Fake {
        no_keyring: true,
        ..configured("https://music.example.com")
    };
    let failed = run("", |console| logout(&broken, console));
    assert!(failed.result.is_err());
    assert!(!failed.output.contains("olvidada"));
}

#[test]
fn credentials_inside_the_address_are_refused_and_never_saved() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let url = server.uri().replace("http://", "http://ana:hunter2@"); // secret-scan:allow
    let profile = Fake::default();

    let run = do_login(&profile, &runtime, &format!("{url}\nana\n"));

    let message = message(&run);
    assert!(
        message.contains("no pongas usuario ni contraseña"),
        "{message}"
    );
    assert!(!message.contains("hunter2"));
    assert!(run.prompts.is_empty());
    assert!(profile.saved.borrow().is_none());
    // An @ further on is part of the path, not a credential.
    let path = format!("{}/me@home", server.uri());
    let run = do_login(&Fake::default(), &runtime, &format!("{path}\nana\n"));
    assert!(!format!("{:?}", run.result).contains("no pongas"));
}

fn asked(profile: &Fake, runtime: &Runtime) -> Prompt {
    match opening(profile, runtime, Lang::Es) {
        Ok(Opening::Ask(prompt)) => prompt,
        Ok(Opening::Ready(_)) => panic!("did not ask"),
        Err(error) => panic!("{error}"),
    }
}

const REJECTS: &str = r#"{"subsonic-response":{"status":"failed","error":{"code":40}}}"#;

fn entered(server: &str, username: &str) -> Credentials {
    Credentials {
        server: server.to_owned(),
        username: username.to_owned(),
        password: SecretString::from(SECRET),
    }
}

#[test]
fn a_known_password_opens_without_the_login_view() {
    let runtime = Runtime::new().unwrap();
    let server = accepting(&runtime);
    let profile = Fake {
        password: Some("sesame"),
        ..configured(&server.uri())
    };
    let ready = opening(&profile, &runtime, Lang::Es).unwrap();
    assert!(matches!(ready, Opening::Ready(_)));
    assert!(profile.saved.borrow().is_none());
}

#[test]
fn the_login_view_is_asked_for_with_what_is_known() {
    let runtime = Runtime::new().unwrap();

    let first = asked(&Fake::default(), &runtime);
    assert_eq!((first.server.as_str(), first.username.as_str()), ("", ""));
    assert_eq!(first.problem, None);

    let missing = asked(&configured("https://music.example.com"), &runtime);
    assert_eq!(missing.server, "https://music.example.com");
    assert_eq!(missing.username, "ana");
    assert_eq!(missing.problem, None);

    let server = server_answering(&runtime, REJECTS);
    let profile = Fake {
        password: Some("old"),
        ..configured(&server.uri())
    };
    let rejected = asked(&profile, &runtime);
    assert_eq!(rejected.username, "ana");
    assert_eq!(
        rejected.problem,
        Some(Refusal {
            field: Some(Field::Password),
            message: "usuario o contraseña incorrectos".to_owned(),
        })
    );
}

#[test]
fn a_server_that_is_down_is_an_error_when_the_password_is_known() {
    let runtime = Runtime::new().unwrap();
    for url in ["http://127.0.0.1:1", "nonsense"] {
        let profile = Fake {
            password: Some("sesame"),
            ..configured(url)
        };
        let Err(error) = opening(&profile, &runtime, Lang::Es) else {
            panic!("{url} opened");
        };
        let message = error.to_string();
        assert!(!message.contains("sesame"), "{message}");
    }
}

#[test]
fn an_attempt_says_which_field_to_correct() {
    let runtime = Runtime::new().unwrap();
    let wrong = server_answering(&runtime, REJECTS);
    let inside = "http://ana:hunter2@127.0.0.1:1"; // secret-scan:allow
    for (url, field, expected) in [
        (wrong.uri(), Some(Field::Password), "incorrectos"),
        ("nonsense".to_owned(), Some(Field::Server), "no es válida"),
        (inside.to_owned(), Some(Field::Server), "no pongas usuario"),
        ("http://127.0.0.1:1".to_owned(), None, "no se pudo conectar"),
    ] {
        let Err(refusal) = runtime.block_on(attempt(entered(&url, "ana"), None, Lang::Es)) else {
            panic!("{url} connected");
        };
        assert_eq!(refusal.field, field, "{url}");
        assert!(refusal.message.contains(expected), "{}", refusal.message);
        let shown = format!("{refusal:?}");
        assert!(!shown.contains(SECRET) && !shown.contains("hunter2"));
    }

    let right = accepting(&runtime);
    let asked = Some(Transcoding {
        format: tuisonic_domain::Format::Opus,
        max_bit_rate: None,
    });
    let done = runtime.block_on(attempt(entered(&right.uri(), "ana"), asked, Lang::En));
    let Ok(source) = done else {
        panic!("refused");
    };
    // What `[playback]` asks for holds after this login too.
    let track = source.track(1, &song());
    assert!(track.url.expose().contains("format=opus"));
}

#[test]
fn an_accepted_login_is_kept_as_login_keeps_it() {
    let url = "https://music.example.com";
    // Another account: saved, without the old account's command.
    let profile = configured(url);
    assert!(keep(&profile, &entered(url, "bea"), None).unwrap());
    let saved = profile.saved.borrow().clone().unwrap().server.unwrap();
    assert_eq!(
        (saved.username.as_str(), saved.password_command),
        ("bea", None)
    );
    assert_eq!(profile.stored.borrow()[0].1, SECRET);
    assert!(!format!("{:?}", profile.saved.borrow()).contains(SECRET));

    // `login` writes the file even for the same account.
    let profile = configured(url);
    keep(&profile, &entered(url, "ana"), None).unwrap();
    assert_eq!(*profile.saved.borrow(), Some(profile.config.clone()));

    // What was shown and not changed is not written; a change is.
    let shown = || Some((url.to_owned(), "ana".to_owned()));
    let profile = configured(url);
    keep(&profile, &entered(url, "ana"), shown()).unwrap();
    assert!(profile.saved.borrow().is_none());
    keep(&profile, &entered(url, "bea"), shown()).unwrap();
    assert!(profile.saved.borrow().is_some());

    // Without a keyring the server is saved and the password is not.
    let profile = Fake {
        no_keyring: true,
        ..Fake::default()
    };
    assert!(!keep(&profile, &entered(url, "ana"), None).unwrap());
    assert!(profile.saved.borrow().is_some());
    assert!(profile.stored.borrow().is_empty());
}

fn song() -> tuisonic_domain::Song {
    tuisonic_domain::Song {
        id: tuisonic_domain::SongId("1".into()),
        title: "Uno".into(),
        artist: None,
        album: None,
        album_id: None,
        cover: None,
        track: None,
        disc: None,
        year: None,
        duration: None,
        suffix: Some("flac".into()),
        bit_rate: None,
        replay_gain: tuisonic_domain::ReplayGain::default(),
        artist_id: None,
        mark: Default::default(),
    }
}

#[test]
fn a_slow_keyring_is_explained_once_and_a_quick_one_is_not() {
    let told = std::sync::atomic::AtomicUsize::new(0);
    let tell = || {
        told.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    };
    assert_eq!(patiently(Duration::from_secs(60), tell, || 1), 1);
    assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 0);
    // The work lasts until the message is out.
    let (sender, receiver) = mpsc::channel();
    let tell = move || sender.send("told").unwrap();
    let got = patiently(Duration::from_millis(1), tell, || receiver.recv());
    assert_eq!(got, Ok("told"));
}
