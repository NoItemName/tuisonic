use super::*;

fn now() -> NowPlaying<'static> {
    NowPlaying {
        track: Some(1),
        title: Some("Song"),
        artist: Some("Ana"),
        album: Some("One"),
        duration: Some(Duration::from_secs(200)),
        status: Status::Playing,
        position: Duration::from_millis(1_100),
        volume: 0.7,
    }
}

/// The state after a first update, and when that was.
fn served(first: &NowPlaying<'_>) -> (Served, Instant) {
    let at = Instant::now();
    let mut served = Served::new(at);
    served.update(first, at);
    (served, at)
}

fn player(first: &NowPlaying<'_>) -> (Player, Receiver<MediaCommand>) {
    let (commands, received) = mpsc::channel();
    let served = Arc::new(Mutex::new(served(first).0));
    (Player { served, commands }, received)
}

#[test]
fn only_changes_are_told() {
    let at = Instant::now();
    let mut served = Served::new(at);
    let mut state = now();
    state.position = Duration::ZERO;
    assert_eq!(
        served.update(&state, at),
        [Change::Metadata, Change::Status, Change::Volume]
    );
    // Playing along is no news.
    for second in 1..5 {
        let time = Duration::from_secs(second);
        state.position = time;
        assert_eq!(served.update(&state, at + time), []);
        assert_eq!(served.position, second as i64 * 1_000_000);
    }
    state.status = Status::Paused;
    let at = at + Duration::from_secs(5);
    assert_eq!(served.update(&state, at), [Change::Status]);
    state.volume = 0.25;
    assert_eq!(served.update(&state, at), [Change::Volume]);
}

#[test]
fn a_new_track_or_a_late_duration_is_told() {
    let mut state = now();
    state.duration = None;
    let (mut served, at) = served(&state);
    state.duration = Some(Duration::from_secs(90));
    assert_eq!(served.update(&state, at), [Change::Metadata]);
    state.duration = Some(Duration::from_millis(90_400));
    assert_eq!(served.update(&state, at), [], "a finer length is no news");

    // Another track starts anywhere without that being a jump.
    state.track = Some(2);
    state.title = Some("Next");
    state.position = Duration::from_secs(60);
    assert_eq!(served.update(&state, at), [Change::Metadata]);
    assert_eq!(served.song.title.as_deref(), Some("Next"));
}

#[test]
fn jumps_are_told_forwards_and_backwards() {
    let mut state = now();
    let (mut served, at) = served(&state);
    let mut jump =
        |state: &NowPlaying<'_>, millis| served.update(state, at + Duration::from_millis(millis));
    state.position = Duration::from_secs(60);
    assert_eq!(jump(&state, 100), [Change::Seeked(60_000_000)]);
    state.position = Duration::from_secs(50);
    assert_eq!(jump(&state, 200), [Change::Seeked(50_000_000)]);
    // While paused no time passes.
    state.status = Status::Paused;
    assert_eq!(jump(&state, 300), [Change::Status]);
    state.position = Duration::from_secs(55);
    assert_eq!(jump(&state, 60_000), [Change::Seeked(55_000_000)]);
    // With nothing playing there is nowhere to jump.
    state.track = None;
    jump(&state, 60_000);
    state.position = Duration::ZERO;
    assert_eq!(jump(&state, 60_000), []);
}

#[test]
fn the_metadata_has_what_is_known_and_no_address() {
    let (full, _) = player(&now());
    let metadata = full.metadata();
    let mut keys: Vec<_> = metadata.keys().copied().collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "mpris:length",
            "mpris:trackid",
            "xesam:album",
            "xesam:artist",
            "xesam:title"
        ]
    );
    assert_eq!(metadata["mpris:length"], Value::from(200_000_000_i64));
    assert_eq!(
        metadata["xesam:artist"],
        Value::from(vec!["Ana".to_owned()])
    );

    let (empty, _) = player(&NowPlaying {
        track: None,
        title: None,
        artist: None,
        album: None,
        // Does not fit: a server may say anything.
        duration: Some(Duration::from_secs(u64::MAX / 2)),
        ..now()
    });
    let metadata = empty.metadata();
    assert_eq!(metadata.len(), 1);
    let no_track = ObjectPath::try_from(NO_TRACK).unwrap();
    assert_eq!(metadata["mpris:trackid"], Value::from(no_track));
}

#[test]
fn each_call_becomes_its_command() {
    let (player, received) = player(&now());
    player.next();
    player.previous();
    player.pause();
    player.play_pause();
    player.stop();
    player.play();
    player.seek(-5);
    player.set_volume(0.5);
    player.set_volume(-1.0);
    player.set_volume(f64::NAN);
    Root {
        commands: player.commands.clone(),
    }
    .quit();
    assert_eq!(
        received.try_iter().collect::<Vec<_>>(),
        [
            MediaCommand::Next,
            MediaCommand::Previous,
            MediaCommand::Pause,
            MediaCommand::PlayPause,
            MediaCommand::Stop,
            MediaCommand::Play,
            MediaCommand::SeekBy(-5),
            MediaCommand::SetVolume(0.5),
            MediaCommand::SetVolume(0.0),
            MediaCommand::Quit,
        ]
    );
    assert_eq!(player.volume(), 0.7, "asking is not changing");
    assert!(player.open_uri("file:///x").is_err());
    // The application is gone: the request is dropped, not a panic.
    drop(received);
    player.play();
}

#[test]
fn a_position_counts_only_for_the_current_track_and_within_it() {
    let (on, received) = player(&now());
    let current = track_path(Some(1));
    on.set_position(track_path(Some(2)), 5);
    on.set_position(current.clone(), -1);
    on.set_position(current.clone(), 200_000_001);
    assert_eq!(received.try_iter().count(), 0);
    on.set_position(current, 42_000_000);
    let expected = MediaCommand::SetPosition(Duration::from_secs(42));
    assert_eq!(received.try_iter().collect::<Vec<_>>(), [expected]);

    let mut state = now();
    state.track = None;
    let (off, received) = player(&state);
    off.set_position(track_path(None), 5);
    assert_eq!(received.try_iter().count(), 0);
}

#[test]
fn the_status_has_the_names_of_the_specification() {
    for (status, name) in [
        (Status::Playing, "Playing"),
        (Status::Paused, "Paused"),
        (Status::Stopped, "Stopped"),
    ] {
        let (player, _) = player(&NowPlaying { status, ..now() });
        assert_eq!(player.playback_status(), name);
    }
}
