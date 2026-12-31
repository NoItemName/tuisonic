//! Playlist editing: the dialogs, what is asked to be written and what the
//! answer changes on screen.

use rusonic_cli_domain::{
    PlaylistEdit, PlaylistJob, PlaylistNow, PlaylistReport, PlaylistResult, SourceError,
};

use super::*;
use crate::{Command, Dialog, MenuEntry, Subject};

fn ids(numbers: &[u32]) -> Vec<SongId> {
    numbers.iter().map(|n| SongId(format!("s{n}"))).collect()
}

/// What the effects ask to write.
fn jobs(fx: &[Effect]) -> Vec<PlaylistJob> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Playlist(job) => Some(job.clone()),
            _ => None,
        })
        .collect()
}

fn edit(edit: PlaylistEdit) -> PlaylistJob {
    PlaylistJob::Edit {
        id: PlaylistId("pl1".into()),
        name: "List 1".into(),
        edit,
    }
}

fn go(state: &mut State, action: Action) {
    let fx = act(state, action);
    answer_all(state, &fx);
}

/// The list of lists, with `List 1`.
fn lists() -> State {
    let mut state = library();
    go(&mut state, Action::Go(Section::Playlists));
    state
}

/// Inside `List 1`, which holds s10 and s11.
fn inside() -> State {
    let mut state = lists();
    go(&mut state, Action::Enter);
    state
}

fn done(
    state: &mut State,
    job: PlaylistJob,
    result: PlaylistResult,
    now: PlaylistNow,
) -> Vec<Effect> {
    let report = PlaylistReport { result, now };
    send(state, Msg::PlaylistDone(job, Ok(report)))
}

fn holds(name: &str, songs: &[u32]) -> PlaylistNow {
    let mut list = playlist(1);
    list.name = name.into();
    list.song_count = Some(songs.len() as u32);
    PlaylistNow::Holds {
        playlist: list,
        songs: songs.iter().map(|n| song(*n)).collect(),
    }
}

fn shown(state: &State) -> Vec<SongId> {
    match &state.page().unwrap().content {
        Load::Ready(Items::Songs(songs)) => songs.iter().map(|s| s.id.clone()).collect(),
        other => panic!("{other:?}"),
    }
}

fn typed(state: &mut State, text: &str) {
    for c in text.chars() {
        act(state, Action::DialogChar(c));
    }
}

fn commands(state: &State) -> Vec<Command> {
    let menu = state.menu.as_ref().expect("menu");
    menu.entries(true)
        .into_iter()
        .filter_map(|e| match e {
            MenuEntry::Command(c) => Some(c),
            MenuEntry::Stars(_) => None,
        })
        .collect()
}

fn choose(state: &mut State, command: Command) -> Vec<Effect> {
    act(state, Action::ContextMenu);
    let at = commands(state).iter().position(|c| *c == command);
    act(state, Action::MenuChoose(at.expect("offered")))
}

fn picking(state: &State) -> bool {
    matches!(state.dialog, Some(Dialog::Pick(_)))
}

#[test]
fn the_entry_under_the_cursor_is_removed_and_moved_by_position() {
    let mut state = inside();
    act(&mut state, Action::Down);
    let fx = act(&mut state, Action::RemoveFromPlaylist);
    let removal = edit(PlaylistEdit::Remove {
        seen: ids(&[10, 11]),
        index: 1,
    });
    assert_eq!(jobs(&fx), std::slice::from_ref(&removal));
    // Nothing changes until the server answers, and nothing else is sent.
    assert_eq!(shown(&state), ids(&[10, 11]));
    assert!(jobs(&act(&mut state, Action::MoveUp)).is_empty());
    assert_eq!(last_toast(&state), Some(Text::PlaylistBusy.get(state.lang)));

    done(
        &mut state,
        removal,
        PlaylistResult::Done,
        holds("List 1", &[10]),
    );
    assert_eq!(shown(&state), ids(&[10]));
    assert_eq!(cursor(&state), 0);
    assert_eq!(last_toast(&state), Some("Tema quitado de «List 1»"));
    assert_eq!(state.playlists[0].song_count, Some(1));
    // At the ends there is nowhere to move.
    assert!(jobs(&act(&mut state, Action::MoveUp)).is_empty());
    assert!(jobs(&act(&mut state, Action::MoveDown)).is_empty());
}

#[test]
fn the_cursor_follows_the_song_that_moved() {
    let mut state = inside();
    let fx = act(&mut state, Action::MoveDown);
    let moved = edit(PlaylistEdit::Move {
        seen: ids(&[10, 11]),
        from: 0,
        to: 1,
    });
    assert_eq!(jobs(&fx), std::slice::from_ref(&moved));
    done(
        &mut state,
        moved,
        PlaylistResult::Done,
        holds("List 1", &[11, 10]),
    );
    assert_eq!(shown(&state), ids(&[11, 10]));
    assert_eq!(cursor(&state), 1);
    // And the list of lists is up to date underneath.
    act(&mut state, Action::Back);
    assert!(matches!(
        &state.page().unwrap().content,
        Load::Ready(Items::Playlists(all)) if all[0].song_count == Some(2)
    ));
}

#[test]
fn a_list_that_changed_is_reloaded_and_said() {
    let mut state = inside();
    let job = edit(PlaylistEdit::Remove {
        seen: ids(&[10, 11]),
        index: 0,
    });
    act(&mut state, Action::RemoveFromPlaylist);
    done(
        &mut state,
        job,
        PlaylistResult::Changed,
        holds("Renamed", &[12, 10, 11]),
    );
    assert_eq!(shown(&state), ids(&[12, 10, 11]));
    assert_eq!(state.page().unwrap().title, "Renamed");
    assert!(
        last_toast(&state)
            .unwrap()
            .contains("cambió en el servidor")
    );
}

#[test]
fn what_is_not_known_is_asked_again() {
    let mut state = inside();
    let job = edit(PlaylistEdit::Add(ids(&[1])));
    let old = state.page().unwrap().generation;
    let fx = done(
        &mut state,
        job.clone(),
        PlaylistResult::Unconfirmed(SourceError::Unsupported),
        PlaylistNow::Unknown,
    );
    let asked: Vec<Request> = fetches(&fx).into_iter().map(|(_, r)| r).collect();
    assert_eq!(
        asked,
        [
            Request::Playlists,
            Request::PlaylistSongs(PlaylistId("pl1".into()))
        ]
    );
    // A reply older than that is dropped.
    send(&mut state, Msg::Loaded(old, Ok(Items::Songs(songs(1..=1)))));
    assert!(matches!(state.page().unwrap().content, Load::Loading));
    answer_all(&mut state, &fx);
    assert_eq!(shown(&state), ids(&[10, 11]));
    assert!(last_toast(&state).unwrap().contains("No se pudo comprobar"));

    // Failing before writing changes nothing on screen.
    let failed = send(
        &mut state,
        Msg::PlaylistDone(job.clone(), Err(SourceError::Unsupported)),
    );
    assert!(fetches(&failed).is_empty());
    assert!(
        last_toast(&state)
            .unwrap()
            .contains("No se pudo cambiar «List 1»")
    );
    let gone = send(
        &mut state,
        Msg::PlaylistDone(job, Err(SourceError::NotFound)),
    );
    assert_eq!(fetches(&gone).len(), 2);
}

#[test]
fn a_song_goes_to_the_chosen_list() {
    let mut state = library();
    go(&mut state, Action::Go(Section::Random));
    let fx = act(&mut state, Action::AddToPlaylist);
    assert!(picking(&state));
    // Before the lists arrive there is only the new one.
    act(&mut state, Action::Down);
    assert!(matches!(&state.dialog, Some(Dialog::Pick(p)) if p.cursor == 0));
    answer_all(&mut state, &fx);
    act(&mut state, Action::Down);
    act(&mut state, Action::Down);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(jobs(&fx), [edit(PlaylistEdit::Add(ids(&[20])))]);
    assert!(state.dialog.is_none());
    // Busy: the picker stays for later.
    let fx = act(&mut state, Action::AddToPlaylist);
    answer_all(&mut state, &fx);
    assert!(jobs(&act(&mut state, Action::DialogChoose(1))).is_empty());
    assert!(picking(&state));
    act(&mut state, Action::Back);
    assert!(state.dialog.is_none());
}

#[test]
fn an_album_is_asked_for_and_can_start_a_new_list() {
    let mut state = library();
    go(&mut state, Action::Go(Section::Albums));
    let fx = choose(&mut state, Command::AddToList);
    // Its songs have not come yet.
    assert!(jobs(&act(&mut state, Action::Enter)).is_empty());
    assert_eq!(last_toast(&state), Some(Text::Loading.get(state.lang)));
    answer_all(&mut state, &fx);
    act(&mut state, Action::Enter);
    assert!(state.naming());
    typed(&mut state, "  Road x");
    act(&mut state, Action::DialogErase);
    let fx = act(&mut state, Action::Enter);
    let job = PlaylistJob::Create {
        name: "Road".into(),
        songs: ids(&[1, 2, 3]),
    };
    assert_eq!(jobs(&fx), std::slice::from_ref(&job));
    let fx = done(
        &mut state,
        job,
        PlaylistResult::Done,
        holds("Road", &[1, 2, 3]),
    );
    assert!(fx.is_empty());
    assert_eq!(last_toast(&state), Some("Lista creada: «Road»"));
}

#[test]
fn the_queue_goes_whole_and_an_empty_one_says_so() {
    let mut state = library();
    assert!(act(&mut state, Action::AddQueueToPlaylist).is_empty());
    assert_eq!(last_toast(&state), Some(Text::NoSongsToAdd.get(state.lang)));
    state.queue.replace(songs(1..=3), 0);
    go(&mut state, Action::Go(Section::Queue));
    let fx = choose(&mut state, Command::AddQueueToList);
    answer_all(&mut state, &fx);
    let fx = act(&mut state, Action::DialogChoose(1));
    assert_eq!(jobs(&fx), [edit(PlaylistEdit::Add(ids(&[1, 2, 3])))]);
}

#[test]
fn a_picker_whose_lists_or_songs_fail_offers_no_write() {
    let mut state = library();
    go(&mut state, Action::Go(Section::Albums));
    let fx = act(&mut state, Action::AddToPlaylist);
    for (generation, _) in fetches(&fx) {
        send(&mut state, Msg::Loaded(generation, Err("down".into())));
    }
    assert!(picking(&state));
    assert!(jobs(&act(&mut state, Action::Enter)).is_empty());
    assert_eq!(last_toast(&state), Some("down"));
}

#[test]
fn a_new_name_is_required_and_the_same_one_writes_nothing() {
    let mut state = lists();
    act(&mut state, Action::NewPlaylist);
    typed(&mut state, "  ");
    assert!(act(&mut state, Action::Enter).is_empty());
    assert_eq!(last_toast(&state), Some(Text::NameNeeded.get(state.lang)));
    act(&mut state, Action::Back);

    act(&mut state, Action::RenamePlaylist);
    assert!(state.naming());
    assert!(act(&mut state, Action::Enter).is_empty());
    assert!(state.dialog.is_none());

    let fx = choose(&mut state, Command::RenameList);
    assert!(fx.is_empty());
    typed(&mut state, "!");
    let fx = act(&mut state, Action::Enter);
    let job = edit(PlaylistEdit::Rename {
        seen: "List 1".into(),
        name: "List 1!".into(),
    });
    assert_eq!(jobs(&fx), std::slice::from_ref(&job));
    done(
        &mut state,
        job,
        PlaylistResult::Done,
        holds("List 1!", &[10]),
    );
    assert_eq!(state.playlists[0].name, "List 1!");
    assert_eq!(last_toast(&state), Some("Lista renombrada a «List 1!»"));
}

#[test]
fn deleting_asks_first_and_starts_on_no() {
    let mut state = lists();
    act(&mut state, Action::DeletePlaylist);
    assert!(matches!(
        &state.dialog,
        Some(Dialog::Delete { name, yes: false, .. }) if name == "List 1"
    ));
    assert!(act(&mut state, Action::Enter).is_empty());
    assert!(state.dialog.is_none());

    choose(&mut state, Command::DeleteList);
    for toggle in [Action::Up, Action::Down, Action::FocusNext, Action::Up] {
        act(&mut state, toggle);
    }
    let fx = act(&mut state, Action::Enter);
    let job = edit(PlaylistEdit::Delete {
        seen_name: "List 1".into(),
        seen_count: Some(2),
        seen: None,
    });
    assert_eq!(jobs(&fx), std::slice::from_ref(&job));
    done(&mut state, job, PlaylistResult::Done, PlaylistNow::Gone);
    assert!(state.playlists.is_empty());
    assert!(matches!(
        &state.page().unwrap().content,
        Load::Ready(items) if items.is_empty()
    ));
}

#[test]
fn deleting_the_open_list_goes_back_to_the_others() {
    let mut state = inside();
    act(&mut state, Action::DeletePlaylist);
    let fx = act(&mut state, Action::DialogChoose(0));
    let job = jobs(&fx).remove(0);
    done(&mut state, job, PlaylistResult::Done, PlaylistNow::Gone);
    assert_eq!(state.stacks[Section::Playlists.index()].len(), 1);
}

#[test]
fn somebody_elses_list_is_not_offered_for_editing() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Playlists));
    let mut foreign = playlist(1);
    foreign.read_only = true;
    for (generation, _) in fetches(&fx) {
        let lists = Items::Playlists(vec![foreign.clone()]);
        send(&mut state, Msg::Loaded(generation, Ok(lists)));
    }
    act(&mut state, Action::ContextMenu);
    assert!(!commands(&state).contains(&Command::DeleteList));
    act(&mut state, Action::MenuClose);
    for action in [Action::RenamePlaylist, Action::DeletePlaylist] {
        assert!(!state.usable(action));
        act(&mut state, action);
        assert!(state.dialog.is_none());
        assert!(last_toast(&state).unwrap().contains("no es tuya"));
    }
    go(&mut state, Action::Enter);
    for action in [Action::RemoveFromPlaylist, Action::MoveDown] {
        assert!(!state.usable(action));
        state.toasts.clear();
        assert!(act(&mut state, action).is_empty());
        assert!(last_toast(&state).unwrap().contains("no es tuya"));
    }
    let fx = act(&mut state, Action::AddToPlaylist);
    answer_all(&mut state, &fx);
    assert!(matches!(
        &state.dialog,
        Some(Dialog::Pick(p)) if p.offered().len() == 1 && !p.offered()[0].read_only
    ));
}

#[test]
fn the_menu_of_an_entry_edits_the_list_it_was_opened_on() {
    let mut state = inside();
    act(&mut state, Action::ContextMenu);
    let offered = commands(&state);
    assert!(offered.contains(&Command::MoveDown) && !offered.contains(&Command::MoveUp));
    act(&mut state, Action::MenuClose);

    act(&mut state, Action::ContextMenu);
    // Another content arrives under the menu: the write still says what was seen.
    let generation = state.page().unwrap().generation;
    send(
        &mut state,
        Msg::Loaded(generation, Ok(Items::Songs(songs(1..=3)))),
    );
    let fx = act(&mut state, Action::RemoveFromPlaylist);
    assert_eq!(
        jobs(&fx),
        [edit(PlaylistEdit::Remove {
            seen: ids(&[10, 11]),
            index: 0
        })]
    );

    let mut state = inside();
    act(&mut state, Action::Down);
    let fx = choose(&mut state, Command::MoveUp);
    assert_eq!(jobs(&fx).len(), 1);
    let mut state = inside();
    assert_eq!(jobs(&choose(&mut state, Command::MoveDown)).len(), 1);
    let mut state = inside();
    assert_eq!(jobs(&choose(&mut state, Command::RemoveFromList)).len(), 1);
}

#[test]
fn a_dialog_keeps_the_keys_under_it_and_lets_the_music_go_on() {
    let mut state = inside();
    state.queue.replace(songs(1..=3), 0);
    act(&mut state, Action::NewPlaylist);
    for swallowed in [
        Action::Append,
        Action::Remove,
        Action::Select(Focus::List, 1),
        Action::DeletePlaylist,
        Action::RemoveFromPlaylist,
        Action::ContextMenu,
    ] {
        assert!(act(&mut state, swallowed).is_empty(), "{swallowed:?}");
        assert!(state.naming(), "{swallowed:?}");
    }
    assert!(!act(&mut state, Action::PlayPause).is_empty());
    assert!(state.naming());
    act(&mut state, Action::CommandPalette);
    assert!(state.dialog.is_none());

    // The other panels do not let one open over them.
    act(&mut state, Action::OpenSettings);
    act(&mut state, Action::NewPlaylist);
    assert!(state.dialog.is_none());
    act(&mut state, Action::Back);
    act(&mut state, Action::Ambient);
    act(&mut state, Action::NewPlaylist);
    assert!(state.dialog.is_none());
}

#[test]
fn the_keys_of_an_open_menu_act_on_its_row() {
    for (key, expected) in [
        (Action::MoveDown, 1),
        (Action::RemoveFromPlaylist, 1),
        // Not offered on the first entry, nor on a song at all.
        (Action::MoveUp, 0),
        (Action::RenamePlaylist, 0),
        (Action::DeletePlaylist, 0),
        (Action::AddQueueToPlaylist, 0),
    ] {
        let mut state = inside();
        act(&mut state, Action::ContextMenu);
        assert_eq!(jobs(&act(&mut state, key)).len(), expected, "{key:?}");
        assert!(state.dialog.is_none(), "{key:?}");
    }
    let mut state = inside();
    act(&mut state, Action::ContextMenu);
    act(&mut state, Action::AddToPlaylist);
    assert!(picking(&state) && state.menu.is_none());

    for (key, naming) in [
        (Action::RenamePlaylist, true),
        (Action::DeletePlaylist, false),
        (Action::NewPlaylist, true),
    ] {
        let mut state = lists();
        act(&mut state, Action::ContextMenu);
        act(&mut state, key);
        assert!(state.menu.is_none(), "{key:?}");
        assert!(state.dialog.is_some(), "{key:?}");
        assert_eq!(state.naming(), naming, "{key:?}");
    }

    let mut state = queued_songs();
    act(&mut state, Action::ContextMenu);
    act(&mut state, Action::AddQueueToPlaylist);
    assert!(picking(&state));
}

fn queued_songs() -> State {
    let mut state = library();
    state.queue.replace(songs(1..=3), 0);
    go(&mut state, Action::Go(Section::Queue));
    state
}

#[test]
fn rows_without_songs_offer_nothing_to_add() {
    let mut state = library();
    assert!(matches!(state.subject(), Some(Subject::Artist(_))));
    assert!(!state.usable(Action::AddToPlaylist));
    assert!(act(&mut state, Action::AddToPlaylist).is_empty());
    assert!(state.dialog.is_none());
}

#[test]
fn deleting_an_open_list_tells_what_was_seen() {
    let mut state = inside();
    act(&mut state, Action::DeletePlaylist);
    act(&mut state, Action::Up);
    let fx = act(&mut state, Action::Enter);
    let sent = jobs(&fx);
    assert!(matches!(
        &sent[0],
        PlaylistJob::Edit { edit: PlaylistEdit::Delete { seen: Some(seen), .. }, .. }
            if *seen == ids(&[10, 11])
    ));
}

#[test]
fn the_lists_are_read_again_on_each_visit() {
    let mut state = lists();
    act(&mut state, Action::Go(Section::Artists));
    let fx = act(&mut state, Action::Go(Section::Playlists));
    assert!(fetches(&fx).iter().any(|(_, r)| *r == Request::Playlists));
}
