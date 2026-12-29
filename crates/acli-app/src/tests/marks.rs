//! Favorites, ratings, the favorites section and the context menu.

use acli_domain::{Change, Mark, SourceError, Starred, Target};

use super::*;
use crate::{Command, MenuEntry, Setting, Snapshot, Subject, Vacancy};

fn target(n: u32) -> Target {
    Target::Song(SongId(format!("s{n}")))
}

/// What the effects ask to write.
fn writes(fx: &[Effect]) -> Vec<(Target, Change)> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Write(t, c) => Some((t.clone(), *c)),
            _ => None,
        })
        .collect()
}

fn reply(state: &mut State, t: &Target, c: Change, result: Result<(), SourceError>) -> Vec<Effect> {
    send(state, Msg::Written(t.clone(), c, result))
}

fn go(state: &mut State, section: Section) {
    let fx = act(state, Action::Go(section));
    answer_all(state, &fx);
}

fn enter(state: &mut State) {
    let fx = act(state, Action::Enter);
    answer_all(state, &fx);
}

fn listed(state: &State) -> &Items {
    match &state.page().unwrap().content {
        Load::Ready(items) => items,
        other => panic!("{other:?}"),
    }
}

fn starred(state: &State, row: usize) -> bool {
    match listed(state).row(row) {
        Some(Row::Song(s)) => s.mark.starred,
        Some(Row::Album(a)) => a.mark.starred,
        Some(Row::Artist(a)) => a.mark.starred,
        Some(Row::Folder(f)) => f.mark.starred,
        other => panic!("{other:?}"),
    }
}

/// The random songs: s20, s21 and s22.
fn songs_listed() -> State {
    let mut state = library();
    go(&mut state, Section::Random);
    state
}

fn entries(state: &State) -> Vec<MenuEntry> {
    let menu = state.menu.as_ref().expect("menu");
    menu.entries(!state.no_favorites)
}

fn commands(state: &State) -> Vec<Command> {
    entries(state)
        .into_iter()
        .filter_map(|e| match e {
            MenuEntry::Command(c) => Some(c),
            MenuEntry::Stars(_) => None,
        })
        .collect()
}

/// Runs `command` from the menu of the row under the cursor.
fn choose(state: &mut State, command: Command) -> Vec<Effect> {
    act(state, Action::ContextMenu);
    let at = commands(state).iter().position(|c| *c == command);
    act(state, Action::MenuChoose(at.expect("offered")))
}

fn full_song(n: u32) -> Song {
    Song {
        artist: Some("Band".into()),
        album: Some("Record".into()),
        artist_id: Some(ArtistId("ar1".into())),
        album_id: Some(AlbumId("al1".into())),
        ..song(n)
    }
}

fn queued() -> State {
    let mut state = library();
    state.queue.replace((1..=3).map(full_song).collect(), 0);
    go(&mut state, Section::Queue);
    state
}

#[test]
fn a_star_shows_at_once_everywhere_and_is_written_once() {
    let mut state = songs_listed();
    state.queue.replace(vec![song(20), song(1)], 0);
    let before = state.queue.revision();
    let fx = act(&mut state, Action::ToggleFavorite);
    assert_eq!(writes(&fx), [(target(20), Change::Star(true))]);
    assert!(starred(&state, 0));
    assert!(state.queue.entries[0].song.mark.starred);
    assert!(!state.queue.entries[1].song.mark.starred);
    assert!(
        state.queue.revision() > before,
        "queue.json is written again"
    );
    assert!(reply(&mut state, &target(20), Change::Star(true), Ok(())).is_empty());
    // An answer nobody waits for changes nothing.
    assert!(reply(&mut state, &target(20), Change::Star(false), Ok(())).is_empty());
    assert!(starred(&state, 0));
}

#[test]
fn quick_presses_end_as_the_last_one_asked() {
    let mut state = songs_listed();
    let on = Change::Star(true);
    let off = Change::Star(false);
    act(&mut state, Action::ToggleFavorite);
    let fx = act(&mut state, Action::ToggleFavorite);
    assert!(writes(&fx).is_empty(), "one request at a time");
    assert!(!starred(&state, 0));
    let fx = reply(&mut state, &target(20), on, Ok(()));
    assert_eq!(writes(&fx), [(target(20), off)]);
    assert!(reply(&mut state, &target(20), off, Ok(())).is_empty());
    assert!(!starred(&state, 0));
    // Three presses: what was sent is already what is wanted.
    for _ in 0..3 {
        act(&mut state, Action::ToggleFavorite);
    }
    assert!(reply(&mut state, &target(20), on, Ok(())).is_empty());
    assert!(starred(&state, 0));
}

#[test]
fn a_refused_change_is_undone_and_told() {
    let mut state = songs_listed();
    act(&mut state, Action::ToggleFavorite);
    reply(&mut state, &target(20), Change::Star(true), Ok(()));
    act(&mut state, Action::ToggleFavorite);
    // Asked again while the first is on its way: both are dropped.
    act(&mut state, Action::ToggleFavorite);
    let fx = reply(
        &mut state,
        &target(20),
        Change::Star(false),
        Err(SourceError::Forbidden),
    );
    assert!(writes(&fx).is_empty());
    assert!(starred(&state, 0), "as the server holds it");
    let told = last_toast(&state).unwrap();
    assert!(
        told.contains("Song 20") && told.contains("permiso"),
        "{told}"
    );
}

#[test]
fn without_favorites_it_is_said_once_and_ratings_remain() {
    let mut state = songs_listed();
    act(&mut state, Action::ToggleFavorite);
    reply(
        &mut state,
        &target(20),
        Change::Star(true),
        Err(SourceError::Unsupported),
    );
    assert!(state.no_favorites && !starred(&state, 0));
    assert_eq!(state.toasts.len(), 1);
    state.toasts.clear();
    assert!(writes(&act(&mut state, Action::ToggleFavorite)).is_empty());
    assert!(state.toasts.is_empty());
    assert!(!state.usable(Action::ToggleFavorite));
    assert!(!state.usable(Action::FavoritePlaying));
    assert!(state.usable(Action::Rate));
    act(&mut state, Action::ContextMenu);
    assert!(!commands(&state).contains(&Command::Favorite));
    act(&mut state, Action::MenuClose);
    // The section asks for nothing.
    let fx = act(&mut state, Action::Go(Section::Favorites));
    assert!(fetches(&fx).is_empty());
    assert!(listed(&state).is_empty());

    // Told by the profile, the first press says so.
    let mut state = songs_listed();
    state.no_favorites = true;
    assert!(writes(&act(&mut state, Action::ToggleFavorite)).is_empty());
    assert_eq!(state.toasts.len(), 1);
}

#[test]
fn ratings_are_set_changed_and_removed() {
    let mut state = songs_listed();
    let fx = act(&mut state, Action::SetRating(3));
    assert_eq!(writes(&fx), [(target(20), Change::Rate(3))]);
    reply(&mut state, &target(20), Change::Rate(3), Ok(()));
    assert!(writes(&act(&mut state, Action::SetRating(3))).is_empty());
    let fx = act(&mut state, Action::SetRating(0));
    assert_eq!(writes(&fx), [(target(20), Change::Rate(0))]);
    reply(
        &mut state,
        &target(20),
        Change::Rate(0),
        Err(SourceError::Unsupported),
    );
    // Only the rating comes back; favorites stay on offer.
    assert!(matches!(
        listed(&state).row(0),
        Some(Row::Song(s)) if s.mark.rating == Some(3)
    ));
    assert!(!state.no_favorites && state.toasts.len() == 1);
    // An album of the tags cannot be rated.
    go(&mut state, Section::Albums);
    assert!(!state.usable(Action::Rate) && !state.usable(Action::SetRating(1)));
    assert!(writes(&act(&mut state, Action::SetRating(5))).is_empty());
    act(&mut state, Action::Rate);
    assert!(state.menu.is_none());
}

#[test]
fn a_late_list_does_not_undo_what_is_on_its_way() {
    let mut state = songs_listed();
    act(&mut state, Action::ToggleFavorite);
    let fx = act(&mut state, Action::Go(Section::Random));
    answer_all(&mut state, &fx);
    assert!(starred(&state, 0), "the server had not seen the star yet");
}

#[test]
fn what_is_playing_is_starred_from_anywhere() {
    let mut state = playing();
    assert!(state.usable(Action::FavoritePlaying));
    let fx = act(&mut state, Action::FavoritePlaying);
    assert_eq!(writes(&fx), [(target(1), Change::Star(true))]);
    // With the cursor on the panel or in full screen, `s` means it too.
    for full in [false, true] {
        let mut state = playing();
        state.focus = if full { Focus::List } else { Focus::Now };
        state.full = full;
        let fx = act(&mut state, Action::ToggleFavorite);
        assert_eq!(writes(&fx), [(target(1), Change::Star(true))]);
    }
    let mut state = library();
    assert!(writes(&act(&mut state, Action::FavoritePlaying)).is_empty());
    state.focus = Focus::Sidebar;
    assert!(state.subject().is_none() && !state.usable(Action::ContextMenu));
}

fn favorites() -> Items {
    let mut albums = vec![album(1)];
    albums[0].mark.starred = true;
    Items::Favorites(Starred {
        folders: vec![folder(1), folder(2)],
        found: SearchResults {
            artists: vec![artist(1)],
            albums,
            songs: songs(1..=2),
        },
    })
}

fn on_favorites() -> State {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Favorites));
    let (generation, request) = fetches(&fx).remove(0);
    assert_eq!(request, Request::Favorites);
    send(&mut state, Msg::Loaded(generation, Ok(favorites())));
    state
}

#[test]
fn the_favorites_are_grouped_played_and_read_again_on_each_visit() {
    let mut state = on_favorites();
    assert_eq!(listed(&state).len(), 10);
    assert!(matches!(
        listed(&state).row(0),
        Some(Row::Header(Text::Folders))
    ));
    assert!(matches!(
        listed(&state).row(3),
        Some(Row::Header(Text::Artists))
    ));
    assert_eq!(state.page().unwrap().cursor, 1);
    // A folder opens, and Back returns.
    enter(&mut state);
    assert_eq!(state.stacks[Section::Favorites.index()].len(), 2);
    act(&mut state, Action::Back);
    act(&mut state, Action::Bottom);
    enter(&mut state);
    assert_eq!(state.queue.entries.len(), 2);
    assert_eq!(state.queue.current, Some(1));
    // Each kind of row can be marked.
    act(&mut state, Action::Top);
    assert_eq!(state.page().unwrap().cursor, 1);
    for (row, kind) in [
        (1, Target::Folder(FolderId("d1".into()))),
        (4, Target::Artist(ArtistId("ar1".into()))),
    ] {
        act(&mut state, Action::Select(Focus::List, row));
        let fx = act(&mut state, Action::ToggleFavorite);
        assert_eq!(writes(&fx), [(kind, Change::Star(true))]);
        assert!(starred(&state, row));
    }
    act(&mut state, Action::Select(Focus::List, 6));
    let fx = act(&mut state, Action::ToggleFavorite);
    assert_eq!(
        writes(&fx),
        [(Target::Album(AlbumId("al1".into())), Change::Star(false))]
    );
    let fx = act(&mut state, Action::Go(Section::Favorites));
    assert_eq!(fetches(&fx).len(), 1);
}

#[test]
fn hiding_a_folder_reads_the_favorites_again() {
    let mut state = on_favorites();
    state.music_folders = vec![MusicFolder {
        id: MusicFolderId("m1".into()),
        name: "Music".into(),
    }];
    state.settings_panel = Some(0);
    let fx = act(&mut state, Action::SettingsActivate(Setting::ALL.len()));
    assert!(fetches(&fx).iter().any(|(_, r)| *r == Request::Favorites));
    assert_eq!(state.vacancy(), None::<Vacancy>);
}

#[test]
fn every_row_offers_what_fits_it() {
    use Command::*;
    let mut state = library();
    act(&mut state, Action::ContextMenu);
    assert_eq!(commands(&state), [Open, Favorite]);
    act(&mut state, Action::MenuClose);
    go(&mut state, Section::Albums);
    act(&mut state, Action::ContextMenu);
    assert_eq!(
        commands(&state),
        [Play, Append, PlayNext, Open, Favorite, AddToList]
    );
    act(&mut state, Action::ContextMenu);
    assert!(state.menu.is_none(), "the same key closes it");
    go(&mut state, Section::Playlists);
    act(&mut state, Action::ContextMenu);
    assert_eq!(
        commands(&state),
        [Play, Append, PlayNext, Open, RenameList, DeleteList]
    );
    act(&mut state, Action::Back);
    go(&mut state, Section::Random);
    act(&mut state, Action::ContextMenu);
    assert_eq!(
        commands(&state),
        [Play, Append, PlayNext, Favorite, Rate, AddToList]
    );
    act(&mut state, Action::Back);

    let mut state = queued();
    act(&mut state, Action::ContextMenu);
    assert_eq!(
        commands(&state),
        [
            Play,
            GoArtist,
            GoAlbum,
            Favorite,
            Rate,
            AddToList,
            AddQueueToList,
            Remove
        ]
    );

    let folder = Subject::Folder(folder(1));
    assert_eq!(
        folder.commands(true),
        [Play, Append, PlayNext, Open, Favorite, Rate, AddToList]
    );
    let root = Subject::MusicFolder(MusicFolder {
        id: MusicFolderId("m1".into()),
        name: "Music".into(),
    });
    assert_eq!(root.commands(true), [Open]);
    assert_eq!((root.name(), root.target()), ("Music", None));
    assert_eq!(root.mark(), Mark::default());
    let mut by = album(1);
    by.artist_id = Some(ArtistId("ar1".into()));
    assert!(Subject::Album(by).commands(false).contains(&GoArtist));
}

#[test]
fn the_menu_keeps_to_its_row_when_the_list_changes() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Random));
    answer_all(&mut state, &fx);
    act(&mut state, Action::Down);
    act(&mut state, Action::ContextMenu);
    // Another list arrives under the menu.
    let generation = state.page().unwrap().generation;
    send(
        &mut state,
        Msg::Loaded(generation, Ok(Items::Songs(songs(50..=51)))),
    );
    let fx = act(&mut state, Action::ToggleFavorite);
    assert_eq!(writes(&fx), [(target(21), Change::Star(true))]);
    assert!(state.menu.is_none());
    assert!(!starred(&state, 0) && !starred(&state, 1));

    // A queue entry is found by its token, not by its place.
    let mut state = queued();
    act(&mut state, Action::Down);
    act(&mut state, Action::ContextMenu);
    state.queue.remove(0);
    act(&mut state, Action::Remove);
    let titles: Vec<_> = state.queue.entries.iter().map(|e| &e.song.title).collect();
    assert_eq!(titles, ["Song 3"]);
    // And once gone, nothing else is touched.
    for command in [Command::Play, Command::Remove] {
        let mut state = queued();
        act(&mut state, Action::ContextMenu);
        state.queue.remove(0);
        let at = commands(&state).iter().position(|c| *c == command).unwrap();
        let fx = act(&mut state, Action::MenuChoose(at));
        assert!(plays(&fx).is_empty());
        assert_eq!(state.queue.entries.len(), 2);
        assert!(last_toast(&state).unwrap().contains("ya no está"));
    }
}

#[test]
fn the_menu_plays_and_queues_songs() {
    let mut state = songs_listed();
    act(&mut state, Action::Down);
    let fx = choose(&mut state, Command::Play);
    assert_eq!(state.queue.entries.len(), 3);
    assert_eq!(state.queue.current, Some(1));
    assert_eq!(plays(&fx).len(), 1);
    choose(&mut state, Command::Append);
    choose(&mut state, Command::PlayNext);
    assert_eq!(state.queue.entries.len(), 5);

    let mut state = queued();
    act(&mut state, Action::Bottom);
    let fx = choose(&mut state, Command::Play);
    assert_eq!((state.queue.current, plays(&fx).len()), (Some(2), 1));
    choose(&mut state, Command::Remove);
    assert_eq!(state.queue.entries.len(), 2);
    let fx = choose(&mut state, Command::Favorite);
    assert_eq!(writes(&fx).len(), 1);
}

#[test]
fn the_menu_asks_for_the_songs_of_what_holds_them() {
    for section in [Section::Albums, Section::Playlists] {
        let mut state = library();
        go(&mut state, section);
        let fx = choose(&mut state, Command::Play);
        assert!(plays(&fx).is_empty());
        let fx = answer_all(&mut state, &fx);
        assert_eq!(plays(&fx).len(), 1);
        assert_eq!(state.queue.current, Some(0));
        let queued = state.queue.entries.len();
        let fx = choose(&mut state, Command::Append);
        answer_all(&mut state, &fx);
        assert!(state.queue.entries.len() > queued);
    }
    // Nothing to play, or no answer, is said.
    for result in [Ok(Items::Songs(Vec::new())), Err("caído".to_owned())] {
        let mut state = library();
        go(&mut state, Section::Albums);
        let fx = choose(&mut state, Command::Play);
        let (generation, _) = fetches(&fx)[0];
        send(&mut state, Msg::Loaded(generation, result));
        assert!(state.queue.entries.is_empty() && state.toasts.len() == 1);
    }
    // Playing something else meanwhile cancels it.
    let mut state = songs_listed();
    state.queue.replace(songs(1..=2), 0);
    go(&mut state, Section::Albums);
    let slow = choose(&mut state, Command::Play);
    act(&mut state, Action::Stop);
    assert!(plays(&answer_all(&mut state, &slow)).is_empty());
}

#[test]
fn the_menu_opens_what_the_row_names() {
    for (section, expected) in [
        (
            Section::Artists,
            Request::ArtistAlbums(ArtistId("ar1".into())),
        ),
        (Section::Albums, Request::AlbumSongs(AlbumId("al1".into()))),
        (
            Section::Playlists,
            Request::PlaylistSongs(PlaylistId("pl1".into())),
        ),
    ] {
        let mut state = library();
        go(&mut state, section);
        let fx = choose(&mut state, Command::Open);
        assert_eq!(fetches(&fx)[0].1, expected);
        assert_eq!(state.stacks[section.index()].len(), 2);
    }
    let mut state = on_favorites();
    let fx = choose(&mut state, Command::Open);
    assert_eq!(fetches(&fx)[0].1, Request::Directory(FolderId("d1".into())));
    // From the queue, which has no levels, the albums section holds them.
    for (command, expected) in [
        (
            Command::GoArtist,
            Request::ArtistAlbums(ArtistId("ar1".into())),
        ),
        (Command::GoAlbum, Request::AlbumSongs(AlbumId("al1".into()))),
    ] {
        let mut state = queued();
        let fx = choose(&mut state, command);
        assert!(fetches(&fx).iter().any(|(_, r)| *r == expected));
        assert_eq!(state.section, Section::Albums);
        assert_eq!(state.stacks[Section::Albums.index()].len(), 2);
    }
}

#[test]
fn the_ratings_are_chosen_inside_the_menu() {
    let mut state = songs_listed();
    choose(&mut state, Command::Rate);
    assert_eq!(entries(&state).len(), 6);
    assert_eq!(state.menu.as_ref().unwrap().cursor, 5, "no rating yet");
    act(&mut state, Action::Back);
    let menu = state.menu.as_ref().unwrap();
    assert_eq!(commands(&state)[menu.cursor], Command::Rate);
    act(&mut state, Action::Enter);
    act(&mut state, Action::Up);
    act(&mut state, Action::Scroll(Focus::List, -1));
    let fx = act(&mut state, Action::Enter);
    assert_eq!(writes(&fx), [(target(20), Change::Rate(2))]);
    assert!(state.menu.is_none());

    // Opened straight on them, Back closes.
    act(&mut state, Action::Rate);
    assert_eq!(state.menu.as_ref().unwrap().cursor, 3);
    act(&mut state, Action::Rate);
    act(&mut state, Action::ToggleFavorite);
    assert!(state.menu.is_some());
    act(&mut state, Action::Back);
    assert!(state.menu.is_none());
}

#[test]
fn an_open_menu_takes_the_keys_that_would_act_under_it() {
    let mut state = songs_listed();
    act(&mut state, Action::ContextMenu);
    for (action, cursor) in [
        (Action::Bottom, 5),
        (Action::Down, 5),
        (Action::Top, 0),
        (Action::Up, 0),
        (Action::PageDown, 5),
        (Action::PageUp, 0),
    ] {
        act(&mut state, action);
        assert_eq!(state.menu.as_ref().unwrap().cursor, cursor, "{action:?}");
    }
    for swallowed in [
        Action::FocusNext,
        Action::FocusPrev,
        Action::Focus(Focus::Sidebar),
        Action::Select(Focus::List, 2),
        Action::Crumb(0),
        Action::SetRating(1),
        Action::Remove,
        Action::MenuChoose(99),
    ] {
        assert!(act(&mut state, swallowed).is_empty(), "{swallowed:?}");
        assert!(state.menu.is_some(), "{swallowed:?}");
    }
    assert_eq!(state.page().unwrap().cursor, 0);
    let volume = state.status.volume;
    act(&mut state, Action::VolumeUp);
    assert!(state.status.volume > volume && state.menu.is_some());
    for closing in [
        Action::Search,
        Action::Help,
        Action::FullScreen,
        Action::Lyrics,
        Action::Ambient,
        Action::Gallery,
        Action::OpenSettings,
        Action::CommandPalette,
        Action::Go(Section::Random),
    ] {
        let mut state = songs_listed();
        act(&mut state, Action::ContextMenu);
        act(&mut state, closing);
        assert!(state.menu.is_none(), "{closing:?}");
    }
}

#[test]
fn what_covers_the_list_keeps_it_from_being_marked() {
    for open in [Action::Gallery, Action::OpenSettings, Action::Ambient] {
        let mut state = songs_listed();
        act(&mut state, open);
        for action in [
            Action::ToggleFavorite,
            Action::Rate,
            Action::SetRating(2),
            Action::ContextMenu,
        ] {
            assert!(writes(&act(&mut state, action)).is_empty(), "{open:?}");
            assert!(state.menu.is_none(), "{open:?} {action:?}");
        }
    }
    let mut state = State::default();
    let fx = send(&mut state, Msg::Init);
    let (generation, _) = fetches(&fx)[0];
    send(
        &mut state,
        Msg::Loaded(generation, Ok(Items::Artists(Vec::new()))),
    );
    act(&mut state, Action::ScanLibrary);
    act(&mut state, Action::ContextMenu);
    assert!(state.menu.is_none());
}

#[test]
fn a_restored_queue_is_marked_and_removing_keeps_it_paused() {
    let mut state = library();
    state.restore_queue(&Snapshot {
        songs: songs(1..=2).into(),
        order: [0, 1].into(),
        current: Some(0),
        position: Duration::from_secs(9),
    });
    go(&mut state, Section::Queue);
    let fx = act(&mut state, Action::ToggleFavorite);
    assert_eq!(writes(&fx), [(target(1), Change::Star(true))]);
    let (songs, _) = state.queue.contents();
    assert!(songs[0].mark.starred);
    let fx = choose(&mut state, Command::Remove);
    assert!(plays(&fx).is_empty());
    assert_eq!(state.status.token, current_token(&state));
}

#[test]
fn what_the_menu_plays_beats_an_album_still_on_its_way() {
    let mut state = songs_listed();
    state.album_play = Some((99, Load::Loading));
    assert_eq!(plays(&choose(&mut state, Command::Play)).len(), 1);
    let queued = state.queue.entries.len();
    let late = Msg::Loaded(99, Ok(Items::Songs(songs(7..=7))));
    assert!(plays(&send(&mut state, late)).is_empty());
    assert_eq!(state.queue.entries.len(), queued);
}

#[test]
fn a_rating_the_server_does_not_tell_can_be_removed() {
    let mut state = songs_listed();
    let fx = act(&mut state, Action::SetRating(0));
    assert_eq!(writes(&fx), [(target(20), Change::Rate(0))]);
}
