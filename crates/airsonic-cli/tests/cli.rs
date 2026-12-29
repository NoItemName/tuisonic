//! Integration tests for the `airsonic-cli` binary. Every run gets its own empty
//! home and a session bus that does not exist, so neither the user's files nor
//! the keyring are reached, and none gets as far as opening the sound card.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use tokio::runtime::Runtime;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

fn command(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_airsonic-cli"));
    command.env_clear();
    // Expectations are in Spanish, whatever the machine speaks.
    command.env("LANG", "es_AR.UTF-8");
    // Lets the coverage run collect what the child executed.
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    for name in [
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        command.env(name, home);
    }
    command.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus");
    command
}

fn run(mut command: Command, typed: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The program may exit without reading: a broken pipe is fine.
    let _ = child.stdin.take().unwrap().write_all(typed.as_bytes());
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn with_config(url: &str) -> TempDir {
    let home = TempDir::new().unwrap();
    let dir = home.path().join("airsonic-cli");
    fs::create_dir(&dir).unwrap();
    let config = format!("[server]\nurl = \"{url}\"\nusername = \"ana\"\n");
    fs::write(dir.join("config.toml"), config).unwrap();
    home
}

#[test]
fn version_flag_prints_package_version() {
    let home = TempDir::new().unwrap();
    let mut version = command(home.path());
    version.arg("--version");
    let output = run(version, "");

    assert!(output.status.success());
    assert_eq!(
        text(&output.stdout).trim(),
        format!("airsonic-cli {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn an_unknown_language_is_explained_in_the_one_in_effect() {
    for (locale, hint) in [
        ("es_AR.UTF-8", "usá es o en"),
        ("en_US.UTF-8", "use es or en"),
    ] {
        let home = TempDir::new().unwrap();
        let mut play = command(home.path());
        play.env("LANG", locale).args(["--lang", "fr"]);
        let output = run(play, "");

        assert!(!output.status.success());
        let errors = text(&output.stderr);
        assert!(errors.contains(hint), "{errors}");
    }
}

#[test]
fn login_without_a_terminal_refuses_to_read_the_password() {
    let home = TempDir::new().unwrap();
    let mut login = command(home.path());
    login.arg("login");
    let output = run(login, "http://127.0.0.1:1\nana\nsesame\n");

    assert!(!output.status.success());
    assert!(text(&output.stdout).contains("Usuario: "));
    assert!(text(&output.stderr).contains("AIRSONIC_PASSWORD"));
    assert!(!text(&output.stdout).contains("sesame"));
    assert!(!home.path().join("airsonic-cli").exists());
}

#[test]
fn a_configured_server_that_is_down_is_reported_before_playing() {
    let home = with_config("http://127.0.0.1:1");
    let mut play = command(home.path());
    play.env("AIRSONIC_PASSWORD", "sesame");
    let output = run(play, "");

    assert!(!output.status.success());
    let errors = text(&output.stderr);
    assert!(errors.contains("no se pudo conectar"), "{errors}");
    assert!(!errors.contains("sesame"));
}

#[test]
fn a_password_in_the_config_file_is_rejected_without_printing_it() {
    let home = with_config("http://127.0.0.1:1");
    let path = home.path().join("airsonic-cli/config.toml");
    let mut config = fs::read_to_string(&path).unwrap();
    config.push_str("password = \"sesame\"\n"); // secret-scan:allow
    fs::write(&path, config).unwrap();
    let output = run(command(home.path()), "");

    assert!(!output.status.success());
    let errors = text(&output.stderr);
    assert!(errors.contains("no guardes contraseñas"), "{errors}");
    assert!(!errors.contains("sesame"));
}

#[test]
fn logout_needs_a_configured_server() {
    let home = TempDir::new().unwrap();
    let mut logout = command(home.path());
    logout.arg("logout");
    let output = run(logout, "");

    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("no hay ningún servidor configurado"));
}

#[test]
fn logout_without_a_keyring_says_so() {
    let home = with_config("http://127.0.0.1:1");
    let mut logout = command(home.path());
    logout.arg("logout");
    let output = run(logout, "");

    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("llavero"));
    assert!(!text(&output.stdout).contains("olvidada"));
}

/// A server that accepts anybody, alive as long as the runtime is.
fn server() -> (Runtime, MockServer) {
    let runtime = Runtime::new().unwrap();
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        let body = r#"{"subsonic-response":{"status":"ok"}}"#;
        let ok = ResponseTemplate::new(200).set_body_raw(body, "application/json");
        Mock::given(path("/rest/ping"))
            .respond_with(ok)
            .mount(&server)
            .await;
        server
    });
    (runtime, server)
}

/// Runs the shell `line` on a pseudo terminal of its own, with the environment
/// of `like`, answering each prompt when it shows up. `wrapper` is a program to
/// run it all under. Returns everything the terminal showed.
#[cfg(target_os = "linux")]
fn on_a_terminal(
    like: &Command,
    wrapper: Option<&str>,
    line: &str,
    answers: &[(&str, &str)],
) -> (bool, String) {
    // `timeout` takes the whole group down, so a stuck run leaves nothing behind.
    let mut script = Command::new("timeout");
    script.args(["--signal=KILL", "25"]);
    if let Some(wrapper) = wrapper {
        script.args([wrapper, "--"]);
    }
    script
        .arg("script")
        .env_clear()
        .envs(like.get_envs().filter_map(|(k, v)| Some((k, v?))));
    let mut child = script
        .args(["-qec", line, "/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut keyboard = child.stdin.take().unwrap();
    let mut screen = child.stdout.take().unwrap();
    let (sender, shown) = mpsc::channel();
    std::thread::spawn(move || {
        let mut chunk = [0; 512];
        while let Ok(read @ 1..) = screen.read(&mut chunk) {
            if sender.send(chunk[..read].to_vec()).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    let more = |seen: &mut Vec<u8>| match shown
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        Ok(chunk) => {
            seen.extend(chunk);
            true
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => false,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("stuck at: {}", text(seen)),
    };
    for (prompt, answer) in answers {
        while !text(&seen).contains(prompt) {
            assert!(more(&mut seen), "ended before {prompt}: {}", text(&seen));
        }
        // A line feed right after Escape would read as Alt+Enter.
        let end = if answer.ends_with('\u{1b}') { "" } else { "\n" };
        write!(keyboard, "{answer}{end}").unwrap();
    }
    while more(&mut seen) {}
    (child.wait().unwrap().success(), text(&seen))
}

/// Whether `program` can be run; says which `test` is skipped when it cannot.
#[cfg(target_os = "linux")]
fn available(program: &str, test: &str) -> bool {
    let found = Command::new(program).arg("--version").output().is_ok();
    if !found {
        // Written directly, so the test harness cannot swallow it.
        let _ = writeln!(std::io::stderr(), "\nSKIPPED {test}: {program} is missing");
    }
    found
}

/// What a plain terminal answers when asked what it can do.
#[cfg(target_os = "linux")]
const PLAIN_TERMINAL: (&str, &str) = ("\u{1b}[5n", "\u{1b}[?62c\u{1b}[6;20;10t\u{1b}[0n");

/// Runs the program with `arguments` on a terminal, playing into ALSA's `null`
/// device, and answers each thing it shows.
#[cfg(target_os = "linux")]
fn interact(home: &Path, arguments: &str, answers: &[(&str, &str)]) -> (bool, String) {
    let alsa = home.join("alsa.conf");
    fs::write(&alsa, "pcm.!default { type null }\n").unwrap();
    let mut like = command(home);
    like.env("ALSA_CONFIG_PATH", alsa).env("TERM", "xterm");
    let line = format!(
        "stty cols 120 rows 40 && exec '{}' {arguments}",
        env!("CARGO_BIN_EXE_airsonic-cli")
    );
    let mut all = vec![PLAIN_TERMINAL];
    all.extend_from_slice(answers);
    on_a_terminal(&like, None, &line, &all)
}

/// Fills the login view with `typed` and, once in the library, quits.
#[cfg(target_os = "linux")]
fn login_and_quit(home: &Path, arguments: &str, typed: &str) -> (bool, String) {
    interact(
        home,
        arguments,
        &[("[ Conectar ]", typed), ("Biblioteca", "zq")],
    )
}

/// A server that rejects the first password and accepts the next one.
#[cfg(target_os = "linux")]
fn strict_server() -> (Runtime, MockServer) {
    let answer = |body: &str| ResponseTemplate::new(200).set_body_raw(body, "application/json");
    let rejected = r#"{"subsonic-response":{"status":"failed","error":{"code":40}}}"#;
    let runtime = Runtime::new().unwrap();
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(path("/rest/ping"))
            .respond_with(answer(rejected))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(path("/rest/ping"))
            .respond_with(answer(r#"{"subsonic-response":{"status":"ok"}}"#))
            .mount(&server)
            .await;
        server
    });
    (runtime, server)
}

/// The whole program, playing into ALSA's `null` device (no hardware, no sound)
/// and on a private D-Bus where there is one.
#[cfg(target_os = "linux")]
#[test]
fn the_interface_opens_remembers_a_choice_and_quits() {
    if !available("script", "the interface test") {
        return;
    }
    let (_runtime, server) = server();
    let home = with_config(&server.uri());
    let alsa = home.path().join("alsa.conf");
    fs::write(&alsa, "pcm.!default { type null }\n").unwrap();
    let mut like = command(home.path());
    like.env("AIRSONIC_PASSWORD", "sesame")
        .env("ALSA_CONFIG_PATH", alsa)
        .env("TERM", "xterm");
    let bus = available("dbus-run-session", "media controls in the interface test")
        .then_some("dbus-run-session");
    let line = format!(
        "stty cols 120 rows 40 && exec '{}'",
        env!("CARGO_BIN_EXE_airsonic-cli")
    );

    // First answer the questions about what the terminal can do, as a plain one
    // would; once the frame is drawn, turn shuffle on and quit.
    let answers = [
        ("\u{1b}[5n", "\u{1b}[?62c\u{1b}[6;20;10t\u{1b}[0n"),
        ("╭", "zq"),
    ];
    let (success, screen) = on_a_terminal(&like, bus, &line, &answers);

    assert!(success, "{screen}");
    assert!(!screen.contains("sesame"));
    let saved = fs::read_to_string(home.path().join("airsonic-cli/config.toml")).unwrap();
    assert!(saved.contains("[state]"), "{saved}");
    assert!(saved.contains("shuffle = true"), "{saved}");
    assert!(saved.contains("[server]"), "{saved}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_real_login_writes_the_server_but_never_the_password() {
    if !available("script", "the real login test") {
        return;
    }
    let (_runtime, server) = server();
    let home = TempDir::new().unwrap();

    let typed = format!("{}\nana\nsesame", server.uri());
    let (success, screen) = login_and_quit(home.path(), "login", &typed);

    assert!(success, "{screen}");
    assert!(screen.contains("No hay un llavero disponible"), "{screen}");
    assert!(!screen.contains("sesame"), "echoed: {screen}");
    let config = fs::read_to_string(home.path().join("airsonic-cli/config.toml")).unwrap();
    assert!(config.contains(&server.uri()) && config.contains("\"ana\""));
    assert!(!config.contains("sesame") && !config.contains("password"));

    // The next login offers what was saved: only the password is missing.
    let (success, screen) = login_and_quit(home.path(), "login", "sesame");
    assert!(success, "{screen}");
    assert!(screen.contains(&server.uri()), "{screen}");
    assert!(!screen.contains("sesame"), "echoed: {screen}");
    // Only `[state]` moves: quitting toggled shuffle once more.
    let again = fs::read_to_string(home.path().join("airsonic-cli/config.toml")).unwrap();
    let before_state = |text: &str| text.split("[state]").next().map(str::to_owned);
    assert_eq!(before_state(&again), before_state(&config));
}

#[cfg(target_os = "linux")]
#[test]
fn control_c_at_the_password_cancels_the_login() {
    if !available("script", "the cancelled login test") {
        return;
    }
    let home = TempDir::new().unwrap();

    let typed = "http://127.0.0.1:1\nana\nsesa\u{3}";
    let (success, screen) = interact(home.path(), "login", &[("[ Conectar ]", typed)]);

    assert!(!success);
    assert!(screen.contains("Error: cancelado"), "{screen}");
    assert!(!screen.contains("sesa"), "echoed: {screen}");
    assert!(!home.path().join("airsonic-cli").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn the_first_start_retries_a_wrong_password_and_goes_on_to_the_library() {
    if !available("script", "the first start test") {
        return;
    }
    let (_runtime, server) = strict_server();
    let home = TempDir::new().unwrap();

    let typed = format!("{}\nana\nwrong", server.uri());
    let (success, screen) = interact(
        home.path(),
        "",
        &[
            ("[ Conectar ]", &typed),
            ("incorrectos", "sesame"),
            ("Biblioteca", "zq"),
        ],
    );

    assert!(success, "{screen}");
    assert!(!screen.contains("sesame") && !screen.contains("wrong"));
    let config = fs::read_to_string(home.path().join("airsonic-cli/config.toml")).unwrap();
    assert!(config.contains(&server.uri()) && !config.contains("sesame"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_rejected_password_opens_the_view_with_the_account_filled_in() {
    if !available("script", "the rejected password test") {
        return;
    }
    let (_runtime, server) = strict_server();
    // A password command that prints the wrong one.
    let home = with_config(&server.uri());
    let file = home.path().join("airsonic-cli/config.toml");
    let mut config = fs::read_to_string(&file).unwrap();
    config.push_str("password_command = [\"echo\", \"stale\"]\n"); // secret-scan:allow
    fs::write(&file, &config).unwrap();

    let (success, screen) = login_and_quit(home.path(), "", "sesame");

    assert!(success, "{screen}");
    assert!(screen.contains("incorrectos"), "{screen}");
    assert!(screen.contains(&server.uri()), "{screen}");
    assert!(!screen.contains("sesame") && !screen.contains("stale"));
    // The account did not change, so the file is left as it was.
    let after = fs::read_to_string(&file).unwrap();
    assert_eq!(
        after.split("\n[state]").next().unwrap().trim(),
        config.trim()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn escape_leaves_the_first_start_without_saving_anything() {
    if !available("script", "the escape test") {
        return;
    }
    let home = TempDir::new().unwrap();

    let (success, screen) = interact(home.path(), "", &[("[ Conectar ]", "\u{1b}")]);

    assert!(!success);
    assert!(screen.contains("Error: cancelado"), "{screen}");
    // Back to the normal screen, with the modes off again.
    for reset in ["\u{1b}[?1049l", "\u{1b}[?2004l", "\u{1b}[?1000l"] {
        assert!(screen.contains(reset), "{reset:?}: {screen:?}");
    }
    assert!(!home.path().join("airsonic-cli").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn without_a_sound_device_playing_fails_cleanly() {
    let (_runtime, server) = server();
    let home = with_config(&server.uri());
    // An empty ALSA configuration defines no device at all, so none is opened.
    let alsa = home.path().join("alsa.conf");
    fs::write(&alsa, "").unwrap();
    let mut play = command(home.path());
    play.env("AIRSONIC_PASSWORD", "sesame")
        .env("ALSA_CONFIG_PATH", alsa);
    // And no terminal either, should a device appear after all.
    let mut detached = Command::new("setsid");
    detached
        .arg("--wait")
        .arg(play.get_program())
        .env_clear()
        .envs(play.get_envs().filter_map(|(k, v)| Some((k, v?))));

    let output = run(detached, "");

    assert!(!output.status.success());
    let errors = text(&output.stderr);
    assert!(!errors.contains("no se pudo conectar"), "{errors}");
    assert!(
        errors.contains("audio") || errors.contains("device"),
        "{errors}"
    );
    assert!(!errors.contains("sesame"));
}

const MCP_CALL: &str = concat!(
    r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"now_playing"}}"#,
    "\n"
);

#[test]
fn mcp_says_so_when_the_interface_is_not_open() {
    let home = TempDir::new().unwrap();
    let mut mcp = command(home.path());
    mcp.arg("mcp");
    let output = run(mcp, MCP_CALL);

    assert!(output.status.success());
    let out = text(&output.stdout);
    assert!(out.contains("airsonic-cli no está abierto"), "{out}");
    assert!(out.contains(r#""isError":true"#), "{out}");
}

#[test]
fn mcp_forwards_calls_to_the_socket_of_the_interface() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;

    let home = TempDir::new().unwrap();
    let listener = UnixListener::bind(home.path().join("airsonic-cli.sock")).unwrap();
    let interface = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        writeln!(stream, r#"{{"text":"sonando","isError":false}}"#).unwrap();
        line
    });
    let mut mcp = command(home.path());
    mcp.arg("mcp");
    let output = run(mcp, MCP_CALL);

    let out = text(&output.stdout);
    assert!(out.contains(r#""text":"sonando""#), "{out}");
    assert!(interface.join().unwrap().contains("now_playing"));
}

/// A real character frame to copy into the art folders of the tests.
fn sample_frame() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sprites/gato/idle.png");
    fs::read(path).unwrap()
}

#[test]
fn art_lists_the_built_in_art_without_a_server_or_password() {
    let home = TempDir::new().unwrap();
    let mut art = command(home.path());
    art.args(["art", "list"]);
    let output = run(art, "");

    assert!(output.status.success());
    let out = text(&output.stdout);
    assert!(out.contains("Personajes"), "{out}");
    assert!(out.contains("  gato: Gato (integrado)"), "{out}");
    assert!(!text(&output.stderr).contains("contraseña"));
}

#[test]
fn art_lists_in_english_with_lang() {
    let home = TempDir::new().unwrap();
    let mut art = command(home.path());
    art.args(["--lang", "en", "art", "list"]);
    let output = run(art, "");

    assert!(output.status.success());
    assert!(text(&output.stdout).contains("  gato: Cat (built-in)"));
}

#[test]
fn art_check_of_a_clean_folder_succeeds() {
    let home = TempDir::new().unwrap();
    let folder = home.path().join("mine");
    fs::create_dir_all(folder.join("sprites/mio")).unwrap();
    fs::write(folder.join("sprites/mio/idle.png"), sample_frame()).unwrap();
    let mut art = command(home.path());
    art.arg("art").arg("check").arg(&folder);
    let output = run(art, "");

    assert!(output.status.success());
    assert_eq!(
        text(&output.stdout),
        "Sin problemas: 1 personajes y 0 escenas\n"
    );
}

#[test]
fn art_check_of_the_users_folder_fails_on_a_broken_file() {
    let home = TempDir::new().unwrap();
    let broken = home.path().join("airsonic-cli/sprites/roto");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join("idle.png"), b"not a png").unwrap();
    let mut art = command(home.path());
    art.args(["art", "check"]);
    let output = run(art, "");

    assert!(!output.status.success());
    let out = text(&output.stdout);
    assert!(out.contains("aviso: "), "{out}");
    assert!(out.contains("roto"), "{out}");
    assert!(text(&output.stderr).contains("1 archivo(s) con problemas"));
}

#[test]
fn art_check_of_a_missing_folder_fails() {
    let home = TempDir::new().unwrap();
    let mut art = command(home.path());
    art.args(["art", "check"]).arg(home.path().join("nope"));
    let output = run(art, "");

    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("no existe la carpeta"));
}

#[test]
fn art_preview_draws_a_picture_in_colour() {
    let home = TempDir::new().unwrap();
    let mut art = command(home.path());
    art.args(["art", "preview", "gato"]);
    let output = run(art, "");

    assert!(output.status.success());
    let out = text(&output.stdout);
    assert_eq!(out.lines().count(), 24);
    assert!(out.contains("\x1b[38;2;"));
}

#[test]
fn art_preview_of_an_unknown_name_fails() {
    let home = TempDir::new().unwrap();
    let mut art = command(home.path());
    art.args(["art", "preview", "nadie"]);
    let output = run(art, "");

    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("nadie"));
}
