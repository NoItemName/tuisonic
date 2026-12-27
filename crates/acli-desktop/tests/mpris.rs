//! The real D-Bus service, only ever on a private bus or on none at all. Each
//! test runs itself again in a child process with its own environment.
#![cfg(all(unix, not(target_os = "macos")))]
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::process::Command;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use acli_desktop::{MediaCommand, MediaControls, NowPlaying, Status};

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
    for program in ["dbus-run-session", "playerctl"] {
        if Command::new(program).arg("--version").output().is_err() {
            // Written directly, so the test harness cannot swallow it.
            let _ = writeln!(std::io::stderr(), "\nSKIPPED {test}: {program} is missing");
            return;
        }
    }
    let mut command = Command::new("dbus-run-session");
    command.arg("--").env_remove("DBUS_SESSION_BUS_ADDRESS");
    run_child(command, test);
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

fn exercise() {
    const PLAYER: &str = "airsonic_cli";
    let (mut controls, commands) = MediaControls::start().unwrap();
    let now = NowPlaying {
        track: Some(1),
        title: Some("Song"),
        artist: Some("Ana"),
        album: Some("One"),
        duration: Some(Duration::from_secs(200)),
        status: Status::Playing,
        position: Duration::from_secs(5),
        volume: 0.7,
    };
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

    // A second player must not fail for wanting the same name.
    let (mut second, _commands) = MediaControls::start().unwrap();
    second.update(&now);
    let name = format!("{PLAYER}.instance{}", std::process::id());
    until("the second instance", || {
        playerctl(&name, &["status"]) == "Playing"
    });
}
