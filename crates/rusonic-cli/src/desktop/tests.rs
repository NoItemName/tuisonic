use std::sync::mpsc;
use std::time::Duration;

use rusonic_cli_domain::{Song, SongId};

use super::*;

type Published = (Option<u64>, Option<String>, Option<Duration>, Status);

#[derive(Default)]
struct Fake(Vec<Published>);

impl Publish for Fake {
    fn update(&mut self, now: &NowPlaying<'_>) {
        let text = format!(
            "{}|{}|{}",
            now.title.unwrap_or("-"),
            now.artist.unwrap_or("-"),
            now.album.unwrap_or("-")
        );
        self.0
            .push((now.track, Some(text), now.duration, now.status));
    }
}

fn remote() -> (Desktop<Fake>, mpsc::Sender<MediaCommand>) {
    let (sender, commands) = mpsc::channel();
    let desktop = Desktop {
        controls: Fake::default(),
        commands,
    };
    (desktop, sender)
}

#[test]
fn queued_commands_become_actions_once_and_in_order() {
    let (mut desktop, sender) = remote();
    let to = Duration::from_secs(9);
    let cases = [
        (MediaCommand::PlayPause, Action::PlayPause),
        (MediaCommand::Play, Action::Play),
        (MediaCommand::Pause, Action::Pause),
        (MediaCommand::Stop, Action::Stop),
        (MediaCommand::Next, Action::Next),
        (MediaCommand::Previous, Action::Previous),
        (MediaCommand::SeekBy(-5), Action::SeekBy(-5)),
        (MediaCommand::SetPosition(to), Action::SeekTo(to)),
        (MediaCommand::SetVolume(0.4), Action::SetVolume(0.4)),
        (MediaCommand::Quit, Action::Quit),
    ];
    for (command, _) in cases {
        sender.send(command).unwrap();
    }
    assert_eq!(desktop.actions(), cases.map(|(_, action)| action));
    assert!(desktop.actions().is_empty());
}

#[test]
fn an_empty_queue_publishes_a_stopped_player() {
    let (mut desktop, _) = remote();
    desktop.publish(&State::default());
    assert_eq!(
        desktop.controls.0,
        [(None, Some("-|-|-".to_owned()), None, Status::Stopped)]
    );
}

#[test]
fn the_current_song_and_player_state_are_published() {
    let (mut desktop, _) = remote();
    let mut state = State::default();
    let tagged = Duration::from_secs(100);
    let song = Song {
        id: SongId("1".to_owned()),
        title: "T".to_owned(),
        artist: Some("Ar".to_owned()),
        album: Some("Al".to_owned()),
        album_id: None,
        cover: None,
        track: None,
        disc: None,
        year: None,
        duration: Some(tagged),
        suffix: None,
        bit_rate: None,
        replay_gain: Default::default(),
        artist_id: None,
        mark: Default::default(),
    };
    state.queue.replace(vec![song], 0);
    let token = state.queue.current_entry().map(|e| e.token);
    let decoded = Duration::from_secs(101);
    for (player, reported, status, length) in [
        (PlayState::Loading, None, Status::Playing, tagged),
        (PlayState::Playing, Some(decoded), Status::Playing, decoded),
        (PlayState::Paused, Some(decoded), Status::Paused, decoded),
        (PlayState::Stopped, None, Status::Stopped, tagged),
    ] {
        state.status.state = player;
        state.status.duration = reported;
        desktop.publish(&state);
        assert_eq!(
            desktop.controls.0.pop(),
            Some((token, Some("T|Ar|Al".to_owned()), Some(length), status))
        );
    }
}
