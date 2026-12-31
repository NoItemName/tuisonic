//! The restored queue, scrobbling and the lyrics.

use std::sync::Arc;

use tuisonic_domain::{LyricLine, Lyrics};

use super::*;
use crate::{Setting, Snapshot};

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// Three songs, the second one at 1:00.
fn saved() -> Snapshot {
    Snapshot {
        songs: Arc::from(songs(1..=3)),
        order: Arc::from([2, 0, 1]),
        current: Some(1),
        position: secs(60),
    }
}

fn restored() -> State {
    let mut state = library();
    state.restore_queue(&saved());
    state
}

/// A fresh report of a player with nothing loaded.
fn idle(state: &mut State) {
    send(state, Msg::Status(PlayerStatus::default()));
}

fn seeks(fx: &[Effect]) -> Vec<Duration> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Seek(to) => Some(*to),
            _ => None,
        })
        .collect()
}

fn shown(state: &State) -> (PlayState, Option<u64>, Duration) {
    let status = &state.status;
    (status.state, status.token, status.position)
}

#[test]
fn a_restored_queue_waits_paused_without_asking_for_audio() {
    let mut state = library();
    state.restore_queue(&saved());
    let token = current_token(&state);
    assert_eq!(state.queue_cursor, 1);
    idle(&mut state);
    idle(&mut state);
    assert_eq!(shown(&state), (PlayState::Paused, token, secs(60)));
    assert_eq!(state.status.duration, Some(secs(200)));

    // Nothing done while waiting reaches the player.
    let mut fx = Vec::new();
    for action in [
        Action::Shuffle,
        Action::Repeat,
        Action::Pause,
        Action::SeekForward,
    ] {
        fx.extend(act(&mut state, action));
    }
    state.focus = Focus::List;
    assert!(plays(&fx).is_empty() && seeks(&fx).is_empty());
    assert!(prepared(&fx).is_none_or(|next| next.is_none()));
    assert_eq!(shown(&state), (PlayState::Paused, token, secs(70)));
}

#[test]
fn playing_a_restored_queue_goes_on_from_where_it_was() {
    for action in [Action::PlayPause, Action::Play] {
        let mut state = restored();
        let fx = act(&mut state, action);
        assert_eq!(plays(&fx), [token_at(&state, 1)]);
        assert_eq!(seeks(&fx), [secs(60)]);
        assert!(prepared(&fx).flatten().is_some());
        // From now on the player is believed.
        idle(&mut state);
        assert_eq!(state.status.state, PlayState::Stopped);
    }
}

#[test]
fn the_start_of_a_restored_queue_needs_no_seek() {
    let mut state = library();
    state.restore_queue(&Snapshot {
        position: Duration::ZERO,
        ..saved()
    });
    let fx = act(&mut state, Action::PlayPause);
    assert_eq!((plays(&fx).len(), seeks(&fx).len()), (1, 0));
}

#[test]
fn stopping_or_leaving_the_song_forgets_the_position() {
    let mut state = restored();
    act(&mut state, Action::Stop);
    idle(&mut state);
    assert_eq!(state.status.state, PlayState::Stopped);

    let mut state = restored();
    let fx = act(&mut state, Action::Next);
    assert_eq!(plays(&fx).len(), 1);
    assert!(seeks(&fx).is_empty());

    // Going back past three seconds restarts it, still paused.
    let mut state = restored();
    act(&mut state, Action::Previous);
    idle(&mut state);
    assert_eq!(state.status.state, PlayState::Paused);
    assert_eq!(state.status.position, Duration::ZERO);
}

#[test]
fn removing_from_a_waiting_queue_keeps_it_paused() {
    let mut state = restored();
    act(&mut state, Action::Go(Section::Queue));
    state.queue_cursor = 1;
    let fx = act(&mut state, Action::Remove);
    assert!(plays(&fx).is_empty());
    idle(&mut state);
    let token = current_token(&state);
    assert_eq!(shown(&state), (PlayState::Paused, token, Duration::ZERO));
    state.queue_cursor = 0;
    act(&mut state, Action::Remove);
    state.queue_cursor = 0;
    let fx = act(&mut state, Action::Remove);
    assert!(plays(&fx).is_empty());
    idle(&mut state);
    assert_eq!(state.status.state, PlayState::Stopped);
}

#[test]
fn an_empty_or_cut_queue_restores_as_far_as_it_goes() {
    let mut state = library();
    state.restore_queue(&Snapshot::default());
    idle(&mut state);
    assert!(state.queue.entries.is_empty());
    assert_eq!(state.status.state, PlayState::Stopped);
    state.restore_queue(&Snapshot {
        current: Some(9),
        ..saved()
    });
    assert_eq!(state.queue.entries.len(), 3);
    assert_eq!(state.queue.current, None);
    idle(&mut state);
    assert_eq!(state.status.state, PlayState::Stopped);
}

#[test]
fn the_shuffled_order_comes_back_if_it_fits() {
    for (shuffle, order, expected) in [
        (true, vec![2, 0, 1], Some(vec![2, 0, 1])),
        (false, vec![2, 0, 1], Some(vec![0, 1, 2])),
        // Repeated or missing places: made anew.
        (true, vec![0, 0, 1], None),
        (true, vec![0, 1], None),
        (true, vec![0, 1, 7], None),
    ] {
        let mut state = State::default();
        state.queue.shuffle = shuffle;
        state.restore_queue(&Snapshot {
            order: order.clone().into(),
            ..saved()
        });
        let (songs, found) = state.queue.contents();
        assert_eq!(songs.len(), 3);
        match expected {
            Some(expected) => assert_eq!(found[..], expected, "{order:?}"),
            None => assert_eq!(found[0], 1, "the current one leads: {order:?}"),
        }
    }
}

#[test]
fn the_revision_follows_songs_and_order() {
    let mut state = library();
    let mut last = state.queue.revision();
    let mut changed = |state: &State| {
        let now = state.queue.revision();
        std::mem::replace(&mut last, now) != now
    };
    state.queue.replace(songs(1..=3), 0);
    assert!(changed(&state));
    state.queue.insert(songs(4..=4), true);
    assert!(changed(&state));
    state.queue.remove(3);
    assert!(changed(&state));
    state.queue.current = Some(1);
    assert!(!changed(&state));
}

// ---------------------------------------------------------------- scrobbling

fn scrobbles(fx: &[Effect]) -> Vec<(String, bool)> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Scrobble(id, submission) => Some((id.0.clone(), *submission)),
            _ => None,
        })
        .collect()
}

/// Playing song `n` of 1..=3, whose length is `length`, with scrobbling `on`.
fn listening(on: bool, length: Option<Duration>) -> (State, Vec<(String, bool)>) {
    let mut state = playing();
    state.scrobble = on;
    state.queue.entries[0].song.duration = length;
    state.status.duration = length;
    let token = token_at(&state, 0);
    let fx = send(&mut state, Msg::Player(PlayerEvent::Started(token)));
    (state, scrobbles(&fx))
}

/// Lets `seconds` pass, a second at a time.
fn hear(state: &mut State, seconds: u64) -> Vec<(String, bool)> {
    let mut told = Vec::new();
    for _ in 0..seconds {
        told.extend(scrobbles(&tick(state, 1000)));
    }
    told
}

#[test]
fn a_play_is_announced_and_submitted_once_after_half_of_it() {
    let (mut state, told) = listening(true, Some(secs(200)));
    assert_eq!(told, [("s1".to_owned(), false)]);
    assert!(hear(&mut state, 99).is_empty());
    assert_eq!(hear(&mut state, 1), [("s1".to_owned(), true)]);
    assert!(hear(&mut state, 200).is_empty());
}

#[test]
fn four_minutes_are_enough_for_a_long_song() {
    for length in [Some(secs(3600)), None] {
        let (mut state, _) = listening(true, length);
        assert!(hear(&mut state, 239).is_empty());
        assert_eq!(hear(&mut state, 1).len(), 1, "{length:?}");
    }
}

#[test]
fn only_time_really_heard_counts() {
    let (mut state, _) = listening(true, Some(secs(200)));
    hear(&mut state, 50);
    act(&mut state, Action::SeekTo(secs(190)));
    assert!(hear(&mut state, 1).is_empty(), "skipping is not listening");
    act(&mut state, Action::Pause);
    assert!(hear(&mut state, 500).is_empty());
    act(&mut state, Action::Play);
    state.status.state = PlayState::Loading;
    assert!(hear(&mut state, 500).is_empty());
    state.status.state = PlayState::Playing;
    // Another track than the one that started.
    state.status.token = Some(999);
    assert!(hear(&mut state, 500).is_empty());
    state.status.token = current_token(&state);
    assert_eq!(hear(&mut state, 49), [("s1".to_owned(), true)]);
}

#[test]
fn short_songs_and_a_switch_that_is_off_tell_nothing() {
    for (on, length) in [(true, secs(29)), (false, secs(200))] {
        let (mut state, told) = listening(on, Some(length));
        assert!(told.is_empty());
        assert!(hear(&mut state, 300).is_empty());
    }
    let (mut state, told) = listening(true, Some(secs(30)));
    assert_eq!(told.len(), 1);
    assert_eq!(hear(&mut state, 15).len(), 1);
    // Starting something that is not queued changes nothing.
    let fx = send(&mut state, Msg::Player(PlayerEvent::Started(999)));
    assert!(scrobbles(&fx).is_empty());
}

#[test]
fn each_time_a_song_starts_is_a_new_play() {
    let (mut state, _) = listening(true, Some(secs(200)));
    hear(&mut state, 100);
    let token = token_at(&state, 0);
    let fx = send(&mut state, Msg::Player(PlayerEvent::Started(token)));
    assert_eq!(scrobbles(&fx), [("s1".to_owned(), false)]);
    assert_eq!(hear(&mut state, 100), [("s1".to_owned(), true)]);
}

#[test]
fn the_panel_switches_scrobbling() {
    let mut state = library();
    let row = Setting::ALL
        .iter()
        .position(|s| *s == Setting::Scrobble)
        .expect("listed");
    act(&mut state, Action::OpenSettings);
    act(&mut state, Action::SettingsActivate(row));
    assert_eq!((state.scrobble, state.chosen_scrobble), (true, Some(true)));
    act(&mut state, Action::SettingsActivate(row));
    assert_eq!(
        (state.scrobble, state.chosen_scrobble),
        (false, Some(false))
    );
}

// ---------------------------------------------------------------- lyrics

fn asked(fx: &[Effect]) -> Vec<(u64, String)> {
    fetches(fx)
        .into_iter()
        .filter_map(|(g, request)| match request {
            Request::Lyrics(song) => Some((g, song.id.0)),
            _ => None,
        })
        .collect()
}

fn words(synced: bool) -> Lyrics {
    let at = |n| synced.then(|| secs(n));
    let line = |n, text: &str| LyricLine {
        at: at(n),
        text: text.to_owned(),
    };
    Lyrics {
        synced,
        lines: vec![line(5, "one"), line(10, "two")],
    }
}

#[test]
fn the_lyrics_key_opens_the_full_view_and_asks_once() {
    let mut state = playing();
    let fx = act(&mut state, Action::Lyrics);
    assert!(state.full && state.lyrics_open());
    let wanted = asked(&fx);
    assert_eq!(wanted.len(), 1);
    assert!(matches!(state.lyrics.content, Some(Load::Loading)));
    assert!(asked(&tick(&mut state, 100)).is_empty());

    let reply = Ok(Items::Lyrics(Some(words(true))));
    send(&mut state, Msg::Loaded(wanted[0].0, reply));
    assert_eq!(state.lyric_line(), None);
    state.status.position = secs(7);
    assert_eq!(state.lyric_line(), Some(0));

    // Hidden and shown again, they are still at hand.
    act(&mut state, Action::Lyrics);
    assert!(state.full && !state.lyrics_open());
    assert_eq!(state.lyric_line(), None);
    assert!(asked(&act(&mut state, Action::Lyrics)).is_empty());
}

#[test]
fn a_new_song_drops_the_old_reply() {
    let mut state = playing();
    let old = asked(&act(&mut state, Action::Lyrics))[0].0;
    let new = asked(&act(&mut state, Action::Next));
    assert_eq!(new[0].1, "s2");
    send(
        &mut state,
        Msg::Loaded(old, Ok(Items::Lyrics(Some(words(false))))),
    );
    assert!(matches!(state.lyrics.content, Some(Load::Loading)));
    send(&mut state, Msg::Loaded(new[0].0, Ok(Items::Lyrics(None))));
    assert!(matches!(state.lyrics.content, Some(Load::Ready(None))));
}

#[test]
fn failed_lyrics_are_asked_again_on_the_next_look() {
    let mut state = playing();
    let first = asked(&act(&mut state, Action::Lyrics))[0].0;
    send(&mut state, Msg::Loaded(first, Err("boom".into())));
    assert!(matches!(state.lyrics.content, Some(Load::Failed(_))));
    assert!(asked(&tick(&mut state, 100)).is_empty());
    act(&mut state, Action::Lyrics);
    assert_eq!(asked(&act(&mut state, Action::Lyrics)).len(), 1);
}

#[test]
fn without_a_song_nothing_is_asked() {
    let mut state = library();
    let fx = act(&mut state, Action::Lyrics);
    assert!(asked(&fx).is_empty());
    assert!(state.lyrics.content.is_none());
}

#[test]
fn moving_keys_scroll_the_lyrics_instead_of_the_list() {
    let mut state = playing();
    state.page_rows = 5;
    let cursor = state.page().expect("artists").cursor;
    act(&mut state, Action::Lyrics);
    for (action, expected) in [
        (Action::Down, 1),
        (Action::PageDown, 6),
        (Action::Up, 5),
        (Action::PageUp, 0),
        (Action::Bottom, isize::MAX as usize),
        (Action::Top, 0),
        (Action::Scroll(Focus::List, 3), 3),
    ] {
        act(&mut state, action);
        assert_eq!(state.lyrics.scroll, expected, "{action:?}");
    }
    assert_eq!(state.page().expect("artists").cursor, cursor);
    // With the help over them the keys are not theirs.
    act(&mut state, Action::Help);
    act(&mut state, Action::Down);
    assert_eq!(state.lyrics.scroll, 3);
}

#[test]
fn ambient_mode_has_no_lyrics_and_the_gallery_gives_way() {
    let mut state = playing();
    act(&mut state, Action::Ambient);
    act(&mut state, Action::Lyrics);
    assert!(!state.full);
    act(&mut state, Action::Ambient);
    for open in [Action::Gallery, Action::OpenSettings] {
        state.full = false;
        act(&mut state, open);
        act(&mut state, Action::Lyrics);
        assert!(state.lyrics_open(), "{open:?}");
        assert!(state.gallery.is_none() && state.settings_panel.is_none());
    }
}

/// Whether somebody sings at each of `seconds` of a song with these lines.
fn singing_at(lines: &[(u64, &str)], seconds: &[u64]) -> Vec<bool> {
    let mut state = playing();
    let fx = act(&mut state, Action::Lyrics);
    let lines = lines.iter().map(|(at, text)| LyricLine {
        at: Some(secs(*at)),
        text: (*text).to_owned(),
    });
    let lyrics = Lyrics {
        synced: true,
        lines: lines.collect(),
    };
    let reply = Ok(Items::Lyrics(Some(lyrics)));
    send(&mut state, Msg::Loaded(asked(&fx)[0].0, reply));
    // Hidden again: the words are still at hand.
    act(&mut state, Action::Lyrics);
    let at = |s: &u64| {
        state.status.position = secs(*s);
        state.singing()
    };
    seconds.iter().map(at).collect()
}

#[test]
fn somebody_sings_while_there_are_words() {
    // Nothing before the first line; the last one is sung for eight seconds.
    let lines = [(5, "one"), (10, "two")];
    let found = singing_at(&lines, &[0, 4, 5, 9, 10, 17, 18, 60]);
    assert_eq!(found, [false, false, true, true, true, true, false, false]);
}

#[test]
fn a_breath_does_not_stop_the_singing_and_a_solo_does() {
    // Three seconds between the empty line and the next words, then ten.
    let lines = [(5, "one"), (8, ""), (11, "two"), (14, "♪"), (24, "three")];
    let found = singing_at(&lines, &[7, 8, 10, 11, 13, 14, 20, 23, 24]);
    assert_eq!(
        found,
        [true, true, true, true, true, false, false, false, true]
    );
    // Without a mark for it, a long gap after a line is silence too.
    let lines = [(0, "one"), (11, "two"), (40, "three")];
    let found = singing_at(&lines, &[9, 12, 19, 39, 41]);
    assert_eq!(found, [true, true, false, false, true]);
}

#[test]
fn nobody_sings_without_timed_words_of_this_song() {
    let mut state = playing();
    assert!(!state.singing(), "no words");
    let fx = act(&mut state, Action::Lyrics);
    let generation = asked(&fx)[0].0;
    let reply = |synced| Ok(Items::Lyrics(Some(words(synced))));
    state.status.position = secs(6);
    send(&mut state, Msg::Loaded(generation, reply(false)));
    assert!(!state.singing(), "no times");
    send(&mut state, Msg::Loaded(generation, reply(true)));
    assert!(state.singing());
    // The words at hand are of the song before.
    act(&mut state, Action::Lyrics);
    act(&mut state, Action::Next);
    state.status.position = secs(6);
    assert!(!state.singing());
}

/// Playing the first song with the stage on screen.
fn on_stage() -> (State, Vec<Effect>) {
    let mut state = playing();
    state.stage_visible = true;
    let fx = send(&mut state, Msg::Tick(Duration::ZERO));
    (state, fx)
}

#[test]
fn the_stage_asks_once_for_the_words_of_each_song() {
    let (mut state, fx) = on_stage();
    let first = asked(&fx);
    assert_eq!(first.len(), 1);
    // An error is not said nor tried again.
    send(&mut state, Msg::Loaded(first[0].0, Err("x".into())));
    assert!(state.toasts.is_empty());
    assert!(asked(&send(&mut state, Msg::Tick(Duration::ZERO))).is_empty());
    let next = asked(&act(&mut state, Action::Next));
    assert_eq!(next.len(), 1);
    let reply = Ok(Items::Lyrics(Some(words(true))));
    send(&mut state, Msg::Loaded(next[0].0, reply));
    // The full view uses the same words, and its keys are its own.
    state.lyrics.scroll = 0;
    act(&mut state, Action::Down);
    assert_eq!(state.lyrics.scroll, 0);
    assert!(asked(&act(&mut state, Action::Lyrics)).is_empty());
    assert!(state.lyrics_open() && !state.words_open());
}

#[test]
fn nothing_is_asked_with_the_words_off_or_the_stage_out_of_sight() {
    let mut state = playing();
    assert!(asked(&send(&mut state, Msg::Tick(Duration::ZERO))).is_empty());
    act(&mut state, Action::ToggleWords);
    state.stage_visible = true;
    assert!(asked(&send(&mut state, Msg::Tick(Duration::ZERO))).is_empty());
    assert_eq!(asked(&act(&mut state, Action::ToggleWords)).len(), 1);
}

#[test]
fn the_stage_shows_only_timed_lines_with_words_while_they_are_sung() {
    let line = |at, text: &str| LyricLine {
        at: Some(Duration::from_secs(at)),
        text: text.into(),
    };
    let lines = vec![line(10, "uno"), line(14, "♪"), line(16, "dos")];
    let (mut state, fx) = on_stage();
    let lyrics = Lyrics {
        synced: true,
        lines,
    };
    let reply = Ok(Items::Lyrics(Some(lyrics)));
    send(&mut state, Msg::Loaded(asked(&fx)[0].0, reply));
    for (at, shown) in [
        (5, None),
        (10, Some(0)),
        (14, None),
        (16, Some(2)),
        (60, None),
    ] {
        state.status.position = Duration::from_secs(at);
        assert_eq!(state.sung_line(), shown, "{at}");
    }
    state.status.position = Duration::from_secs(10);
    act(&mut state, Action::ToggleWords);
    assert_eq!(state.sung_line(), None);
}
