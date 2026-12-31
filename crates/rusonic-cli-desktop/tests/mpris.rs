//! The real D-Bus service, only ever on a private bus or on none at all. Each
//! test runs itself again in a child process with its own environment.
#![cfg(all(unix, not(target_os = "macos")))]
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use rusonic_cli_desktop::{MediaCommand, MediaControls, NowPlaying, Status};

/// Set in the child: which half of which test to run.
const CHILD: &str = "ACLI_DESKTOP_CHILD";

fn is_child(test: &str) -> bool {
    std::env::var(CHILD).is_ok_and(|name| name == test)
}

fn run_child(mut command: Command, test: &str) {
    let output = command
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, test)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}\n{errors}");
    assert!(text.contains("1 passed"), "the child ran nothing: {text}");
}

#[test]
fn without_a_session_bus_there_are_no_controls() {
    let test = "without_a_session_bus_there_are_no_controls";
    if is_child(test) {
        assert!(MediaControls::start().is_none());
        return;
    }
    let mut command = Command::new("env");
    command.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus");
    run_child(command, test);
}

#[test]
fn the_service_works_on_a_private_bus() {
    let test = "the_service_works_on_a_private_bus";
    if is_child(test) {
        exercise();
        return;
    }
    if !available(&["dbus-run-session", "dbus-send", "playerctl"], test) {
        return;
    }
    let mut command = Command::new("dbus-run-session");
    command.arg("--").env_remove("DBUS_SESSION_BUS_ADDRESS");
    run_child(command, test);
}

#[test]
fn the_service_comes_back_after_losing_the_bus() {
    let test = "the_service_comes_back_after_losing_the_bus";
    if is_child(test) {
        lose_the_bus();
        return;
    }
    if !available(&["dbus-daemon", "playerctl"], test) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new("env");
    let address = format!("unix:path={}", dir.path().join("bus").display());
    command.env("DBUS_SESSION_BUS_ADDRESS", address);
    run_child(command, test);
}

/// Whether the programs can be run; says which `test` is skipped if not.
fn available(programs: &[&str], test: &str) -> bool {
    for program in programs {
        if Command::new(program).arg("--version").output().is_err() {
            // Written directly, so the test harness cannot swallow it.
            let _ = writeln!(std::io::stderr(), "\nSKIPPED {test}: {program} is missing");
            return false;
        }
    }
    true
}

/// A session bus of this process, killed when dropped.
struct Bus(Child);

impl Bus {
    fn start() -> Self {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
        let socket = Path::new(address.strip_prefix("unix:path=").unwrap());
        let _ = std::fs::remove_file(socket);
        let daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--address", &address])
            .spawn()
            .unwrap();
        let bus = Self(daemon);
        until("the bus", || UnixStream::connect(socket).is_ok());
        bus
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn lose_the_bus() {
    let bus = Bus::start();
    let (mut controls, commands) = MediaControls::start().unwrap();
    let mut now = now();
    controls.update(&now);
    let playing = || playerctl(PLAYER, &["status"]) == "Playing";
    until("the state", playing);

    drop(bus);
    // Changes while there is no bus are not lost, nor do they fail.
    now.track = Some(2);
    now.title = Some("Later");
    controls.update(&now);

    let _bus = Bus::start();
    until("the service again", playing);
    assert_eq!(playerctl(PLAYER, &["metadata", "title"]), "Later");
    playerctl(PLAYER, &["next"]);
    assert_eq!(next(&commands), MediaCommand::Next);

    // Leaving the bus is noticed too.
    drop(controls);
    until("the name to be free", || {
        playerctl(PLAYER, &["status"]).is_empty()
    });
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn playerctl(player: &str, args: &[&str]) -> String {
    let output = Command::new("playerctl")
        .arg(format!("--player={player}"))
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn next(commands: &Receiver<MediaCommand>) -> MediaCommand {
    commands.recv_timeout(Duration::from_secs(10)).unwrap()
}

const PLAYER: &str = "rusonic_cli";

fn now() -> NowPlaying<'static> {
    NowPlaying {
        track: Some(1),
        title: Some("Song"),
        artist: Some("Ana"),
        album: Some("One"),
        duration: Some(Duration::from_secs(200)),
        status: Status::Playing,
        position: Duration::from_secs(5),
        volume: 0.7,
    }
}

fn exercise() {
    let (mut controls, commands) = MediaControls::start().unwrap();
    let mut now = now();
    controls.update(&now);
    until("the state", || {
        playerctl(PLAYER, &["status"]) == "Playing"
            && playerctl(PLAYER, &["metadata", "title"]) == "Song"
            && playerctl(PLAYER, &["volume"]).starts_with("0.7")
    });
    let metadata = playerctl(PLAYER, &["metadata"]);
    assert!(metadata.contains("Ana") && metadata.contains("One"));
    assert!(
        !metadata.contains("Url") && !metadata.contains("://"),
        "{metadata}"
    );

    playerctl(PLAYER, &["next"]);
    assert_eq!(next(&commands), MediaCommand::Next);
    playerctl(PLAYER, &["volume", "0.25"]);
    assert_eq!(next(&commands), MediaCommand::SetVolume(0.25));
    // The application did not take it: the real volume is served again.
    controls.update(&now);
    until("the volume", || {
        playerctl(PLAYER, &["volume"]).starts_with("0.7")
    });

    playerctl(PLAYER, &["position", "42"]);
    let there = Duration::from_secs(42);
    assert_eq!(next(&commands), MediaCommand::SetPosition(there));
    playerctl(PLAYER, &["position", "3-"]);
    assert_eq!(next(&commands), MediaCommand::SeekBy(-3_000_000));
    now.position = there;
    controls.update(&now);
    until("the position", || {
        playerctl(PLAYER, &["position"]).starts_with("42")
    });
    // Everything the specification asks for can be read.
    for interface in ["", ".Player"] {
        let all = Command::new("dbus-send")
            .args(["--session", "--print-reply"])
            .arg(format!("--dest=org.mpris.MediaPlayer2.{PLAYER}"))
            .arg("/org/mpris/MediaPlayer2")
            .arg("org.freedesktop.DBus.Properties.GetAll")
            .arg(format!("string:org.mpris.MediaPlayer2{interface}"))
            .output()
            .unwrap();
        let all = String::from_utf8_lossy(&all.stdout).into_owned();
        let expected: &[&str] = match interface {
            "" => &["Identity", "CanQuit", "CanRaise", "HasTrackList"],
            _ => &["Rate", "MinimumRate", "CanSeek", "CanControl", "Position"],
        };
        for property in expected {
            assert!(all.contains(&format!("\"{property}\"")), "{all}");
        }
    }

    // A second player must not fail for wanting the same name.
    let (mut second, _commands) = MediaControls::start().unwrap();
    second.update(&now);
    let name = format!("{PLAYER}.instance{}", std::process::id());
    until("the second instance", || {
        playerctl(&name, &["status"]) == "Playing"
    });
}
