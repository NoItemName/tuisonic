use super::*;

#[derive(Debug, PartialEq)]
enum Sent {
    Metadata {
        title: Option<String>,
        artist: Option<String>,
        album: Option<String>,
        duration: Option<Duration>,
        cover: Option<String>,
    },
    Playback(MediaPlayback),
    Volume(f64),
}

#[derive(Default)]
struct Fake(Vec<Sent>);

impl Backend for Fake {
    fn set_metadata(&mut self, m: MediaMetadata<'_>) {
        let owned = |s: Option<&str>| s.map(str::to_owned);
        self.0.push(Sent::Metadata {
            title: owned(m.title),
            artist: owned(m.artist),
            album: owned(m.album),
            duration: m.duration,
            cover: owned(m.cover_url),
        });
    }

    fn set_playback(&mut self, playback: MediaPlayback) {
        self.0.push(Sent::Playback(playback));
    }

    fn set_volume(&mut self, volume: f64) {
        self.0.push(Sent::Volume(volume));
    }
}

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

fn publisher() -> (Publisher<Fake>, Arc<AtomicBool>) {
    let written = Arc::new(AtomicBool::new(false));
    (
        Publisher::new(Fake::default(), Arc::clone(&written)),
        written,
    )
}

fn sent(publisher: &mut Publisher<Fake>, now: &NowPlaying<'_>) -> Vec<Sent> {
    publisher.update(now);
    std::mem::take(&mut publisher.inner.0)
}

fn playing(millis: u64) -> Sent {
    Sent::Playback(MediaPlayback::Playing {
        progress: Some(MediaPosition(Duration::from_millis(millis))),
    })
}

#[test]
fn the_first_update_publishes_everything_without_a_cover() {
    let (mut publisher, _) = publisher();
    assert_eq!(
        sent(&mut publisher, &now()),
        [
            Sent::Metadata {
                title: Some("Song".into()),
                artist: Some("Ana".into()),
                album: Some("One".into()),
                duration: Some(Duration::from_secs(200)),
                cover: None,
            },
            playing(1_100),
            Sent::Volume(0.7),
        ]
    );
}

#[test]
fn only_changes_are_published_and_position_once_per_second() {
    let (mut publisher, _) = publisher();
    let mut state = now();
    sent(&mut publisher, &state);

    state.position = Duration::from_millis(1_900);
    assert!(sent(&mut publisher, &state).is_empty());
    state.position = Duration::from_millis(2_000);
    assert_eq!(sent(&mut publisher, &state), [playing(2_000)]);

    state.status = Status::Paused;
    let progress = Some(MediaPosition(state.position));
    assert_eq!(
        sent(&mut publisher, &state),
        [Sent::Playback(MediaPlayback::Paused { progress })]
    );
    state.status = Status::Stopped;
    assert_eq!(
        sent(&mut publisher, &state),
        [Sent::Playback(MediaPlayback::Stopped)]
    );
    state.volume = 0.25;
    assert_eq!(sent(&mut publisher, &state), [Sent::Volume(0.25)]);
}

#[test]
fn a_new_track_or_a_late_duration_republishes_the_metadata() {
    let (mut publisher, _) = publisher();
    let mut state = now();
    state.duration = None;
    sent(&mut publisher, &state);

    state.duration = Some(Duration::from_secs(90));
    let changed = sent(&mut publisher, &state);
    assert!(matches!(changed[..], [Sent::Metadata { duration, .. }] if duration == state.duration));

    state.track = Some(2);
    state.title = Some("Next");
    let changed = sent(&mut publisher, &state);
    assert!(
        matches!(&changed[..], [Sent::Metadata { title, .. }, Sent::Playback(_)]
        if title.as_deref() == Some("Next"))
    );

    state.track = None;
    assert_eq!(sent(&mut publisher, &state).len(), 2);
}

#[test]
fn a_written_volume_is_answered_with_the_real_one() {
    let (mut publisher, written) = publisher();
    let (commands, received) = mpsc::channel();
    let listen = listener(written, commands);
    sent(&mut publisher, &now());

    listen(MediaControlEvent::SetVolume(3.0));

    assert_eq!(received.try_recv(), Ok(MediaCommand::SetVolume(3.0)));
    assert_eq!(sent(&mut publisher, &now()), [Sent::Volume(0.7)]);
    assert!(sent(&mut publisher, &now()).is_empty());
}

#[test]
fn the_listener_ignores_what_it_does_not_support() {
    let (commands, received) = mpsc::channel();
    let listen = listener(Arc::default(), commands);
    listen(MediaControlEvent::Raise);
    listen(MediaControlEvent::OpenUri("file:///x".into()));
    listen(MediaControlEvent::Next);
    assert_eq!(
        received.try_iter().collect::<Vec<_>>(),
        [MediaCommand::Next]
    );
    // The application is gone: the request is dropped, not a panic.
    drop(received);
    listen(MediaControlEvent::Play);
}

#[test]
fn every_desktop_event_becomes_its_command() {
    use MediaControlEvent as E;
    use SeekDirection::{Backward, Forward};
    let second = Duration::from_secs(1);
    let position = Duration::from_secs(42);
    for (event, expected) in [
        (E::Toggle, MediaCommand::PlayPause),
        (E::Play, MediaCommand::Play),
        (E::Pause, MediaCommand::Pause),
        (E::Stop, MediaCommand::Stop),
        (E::Next, MediaCommand::Next),
        (E::Previous, MediaCommand::Previous),
        (E::Seek(Forward), MediaCommand::SeekBy(10_000_000)),
        (E::Seek(Backward), MediaCommand::SeekBy(-10_000_000)),
        (E::SeekBy(Forward, second), MediaCommand::SeekBy(1_000_000)),
        (
            E::SeekBy(Backward, second),
            MediaCommand::SeekBy(-1_000_000),
        ),
        (
            E::SeekBy(Backward, Duration::MAX),
            MediaCommand::SeekBy(-i64::MAX),
        ),
        (
            E::SetPosition(MediaPosition(position)),
            MediaCommand::SetPosition(position),
        ),
        (E::SetVolume(0.5), MediaCommand::SetVolume(0.5)),
        (E::Quit, MediaCommand::Quit),
    ] {
        assert_eq!(command(event.clone()), Some(expected), "{event:?}");
    }
    assert_eq!(command(E::Raise), None);
}

#[test]
fn a_second_instance_takes_its_own_name() {
    assert_eq!(bus_name(false, 7), "airsonic_cli");
    assert_eq!(bus_name(true, 7), "airsonic_cli.instance7");
}

#[test]
fn an_absurd_duration_from_the_server_is_not_published() {
    // souvlaki unwraps the conversion to signed microseconds and would panic.
    let (mut publisher, _) = publisher();
    let mut state = now();
    state.duration = Some(Duration::from_secs(u64::MAX / 2));
    let changed = sent(&mut publisher, &state);
    assert!(matches!(changed[0], Sent::Metadata { duration: None, .. }));
}
