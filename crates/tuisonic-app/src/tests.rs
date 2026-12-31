//! State-machine tests: send messages, then check the state and the exact effects.

use std::time::Duration;

use tuisonic_domain::{
    Album, AlbumId, Artist, ArtistId, Browse, Directory, Folder, FolderId, MusicFolder,
    MusicFolderId, PlayState, PlayerEvent, PlayerStatus, Playlist, PlaylistId, SearchResults, Song,
    SongId, Text,
};

use crate::{
    ALBUM_PAGE, Action, Effect, Focus, Items, Load, Motion, Msg, Repeat, Request, Row, Section,
    Settings, State, Viz, update,
};

mod marks;
mod playlists;
mod session;

// ---------------------------------------------------------------- fixtures

fn song(n: u32) -> Song {
    Song {
        id: SongId(format!("s{n}")),
        title: format!("Song {n}"),
        artist: None,
        album: None,
        album_id: None,
        cover: None,
        track: None,
        disc: None,
        year: None,
        duration: Some(Duration::from_secs(200)),
        suffix: None,
        bit_rate: None,
        replay_gain: Default::default(),
        artist_id: None,
        mark: Default::default(),
    }
}

fn songs(range: std::ops::RangeInclusive<u32>) -> Vec<Song> {
    range.map(song).collect()
}

fn artist(n: u32) -> Artist {
    Artist {
        id: ArtistId(format!("ar{n}")),
        name: format!("Artist {n}"),
        album_count: Some(1),
        mark: Default::default(),
    }
}

fn album(n: u32) -> Album {
    Album {
        id: AlbumId(format!("al{n}")),
        name: format!("Album {n}"),
        artist: None,
        artist_id: None,
        cover: None,
        song_count: Some(2),
        duration: None,
        year: None,
        genre: None,
        mark: Default::default(),
    }
}

fn albums_page(from: u32, count: u32) -> Items {
    Items::Albums((from..from + count).map(album).collect())
}

fn playlist(n: u32) -> Playlist {
    Playlist {
        id: PlaylistId(format!("pl{n}")),
        name: format!("List {n}"),
        song_count: Some(2),
        read_only: false,
    }
}

fn folder(n: u32) -> Folder {
    Folder {
        id: FolderId(format!("d{n}")),
        name: format!("Dir {n}"),
        artist: None,
        cover: None,
        mark: Default::default(),
    }
}

/// What the fake music source answers for each request.
fn answer(request: &Request) -> Items {
    match request {
        Request::Artists => Items::Artists(vec![artist(1), artist(2), artist(3)]),
        Request::MusicFolders => Items::MusicFolders(vec![MusicFolder {
            id: MusicFolderId("m1".into()),
            name: "Music".into(),
        }]),
        Request::FolderIndex(_) | Request::FolderRoots { .. } => Items::Directory(Directory {
            folders: vec![folder(1)],
            ..Default::default()
        }),
        Request::Directory(_) => Items::Directory(Directory {
            folders: vec![folder(2)],
            songs: songs(30..=31),
            ..Default::default()
        }),
        Request::Group(folders) => Items::Directory(Directory {
            folders: folders.clone(),
            ..Default::default()
        }),
        Request::ArtistAlbums(_) | Request::Albums { .. } => {
            Items::Albums(vec![album(1), album(2)])
        }
        Request::FolderSongs(_) => Items::Songs(songs(30..=31)),
        Request::AlbumSongs(_) => Items::Songs(songs(1..=3)),
        Request::PlaylistSongs(_) => Items::Songs(songs(10..=11)),
        Request::Random => Items::Songs(songs(20..=22)),
        Request::Playlists => Items::Playlists(vec![playlist(1)]),
        Request::Search(_) => Items::Search(SearchResults {
            artists: vec![artist(1)],
            albums: vec![album(1)],
            songs: vec![song(1), song(2)],
        }),
        Request::StartScan | Request::ScanStatus => Items::Scan(Default::default()),
        Request::Lyrics(_) => Items::Lyrics(None),
        Request::Favorites => Items::Favorites(Default::default()),
    }
}

fn send(state: &mut State, msg: Msg) -> Vec<Effect> {
    update(state, msg)
}

fn act(state: &mut State, action: Action) -> Vec<Effect> {
    update(state, Msg::Action(action))
}

fn tick(state: &mut State, ms: u64) -> Vec<Effect> {
    update(state, Msg::Tick(Duration::from_millis(ms)))
}

/// Answers every fetch in `fx` with the fake source; returns the effects of the replies.
fn answer_all(state: &mut State, fx: &[Effect]) -> Vec<Effect> {
    let mut out = Vec::new();
    for effect in fx {
        if let Effect::Fetch(generation, request) = effect {
            out.extend(update(state, Msg::Loaded(*generation, Ok(answer(request)))));
        }
    }
    out
}

fn fetches(fx: &[Effect]) -> Vec<(u64, Request)> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Fetch(g, r) => Some((*g, r.clone())),
            _ => None,
        })
        .collect()
}

fn plays(fx: &[Effect]) -> Vec<u64> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Play(t, _) => Some(*t),
            _ => None,
        })
        .collect()
}

/// The token of the last `PrepareNext`, if the effects contain one.
fn prepared(fx: &[Effect]) -> Option<Option<u64>> {
    fx.iter().rev().find_map(|e| match e {
        Effect::PrepareNext(next) => Some(next.as_ref().map(|(t, _)| *t)),
        _ => None,
    })
}

fn has(fx: &[Effect], wanted: impl Fn(&Effect) -> bool) -> bool {
    fx.iter().any(wanted)
}

/// A library with the Artists section loaded.
fn library() -> State {
    let mut state = State::default();
    let fx = send(&mut state, Msg::Init);
    answer_all(&mut state, &fx);
    state
}

/// A library with three songs queued, playing track 0 (duration 200 s).
fn playing() -> State {
    let mut state = library();
    state.queue.replace(songs(1..=3), 0);
    state.status.state = PlayState::Playing;
    state.status.token = current_token(&state);
    state.status.duration = Some(Duration::from_secs(200));
    state
}

fn token_at(state: &State, index: usize) -> u64 {
    state.queue.entries[index].token
}

fn current_token(state: &State) -> Option<u64> {
    state.queue.current_entry().map(|e| e.token)
}

fn last_toast(state: &State) -> Option<&str> {
    state.toasts.last().map(|t| t.text.as_str())
}

fn gallery(state: &State) -> &crate::Gallery {
    state.gallery.as_ref().expect("gallery is open")
}

fn cursor(state: &State) -> usize {
    state.page().expect("page").cursor
}

/// Types `text` into the search box and lets the debounce run out.
fn search_for(state: &mut State, text: &str) -> Vec<Effect> {
    act(state, Action::Search);
    for c in text.chars() {
        act(state, Action::SearchChar(c));
    }
    tick(state, 250)
}

// ---------------------------------------------------------------- queue

mod queue_tests {
    use super::*;
    use crate::Queue;

    fn queue(n: u32) -> Queue {
        let mut q = Queue::default();
        q.replace(songs(1..=n), 0);
        q
    }

    fn titles(q: &Queue) -> Vec<String> {
        q.entries.iter().map(|e| e.song.title.clone()).collect()
    }

    fn title_of_current(q: &Queue) -> Option<String> {
        q.current_entry().map(|e| e.song.title.clone())
    }

    fn token_of(q: &Queue, index: usize) -> u64 {
        q.entries[index].token
    }

    #[test]
    fn replace_makes_the_chosen_index_current() {
        let mut q = Queue::default();
        q.replace(songs(1..=3), 2);
        assert_eq!(q.current, Some(2));
        assert_eq!(title_of_current(&q).as_deref(), Some("Song 3"));
    }

    #[test]
    fn replace_with_an_index_out_of_range_has_no_current() {
        let mut q = Queue::default();
        q.replace(songs(1..=2), 5);
        assert_eq!(q.current, None);
        assert_eq!(q.step(1, true), None);
        assert!(q.following().is_none());
    }

    #[test]
    fn tokens_are_unique_across_replacements() {
        let mut q = queue(2);
        let first: Vec<u64> = q.entries.iter().map(|e| e.token).collect();
        q.replace(songs(1..=2), 0);
        assert!(q.entries.iter().all(|e| !first.contains(&e.token)));
    }

    #[test]
    fn an_empty_queue_has_nothing_to_step_to() {
        let mut q = Queue::default();
        q.reorder();
        assert_eq!(q.step(1, true), None);
        assert_eq!(q.step(-1, false), None);
        assert!(q.following().is_none());
        assert!(q.current_entry().is_none());
        assert!(!q.remove(0));
    }

    #[test]
    fn stepping_stops_at_the_ends_when_not_repeating() {
        let mut q = queue(3);
        assert_eq!(q.step(1, false), Some(1));
        q.current = Some(2);
        assert_eq!(q.step(1, false), None);
        assert_eq!(q.step(-1, false), Some(1));
        q.current = Some(0);
        assert_eq!(q.step(-1, false), None);
    }

    #[test]
    fn repeat_all_wraps_in_both_directions() {
        let mut q = queue(3);
        q.repeat = Repeat::All;
        q.current = Some(2);
        assert_eq!(q.step(1, false), Some(0));
        q.current = Some(0);
        assert_eq!(q.step(-1, true), Some(2));
    }

    #[test]
    fn repeat_one_repeats_on_automatic_advance_but_moves_by_hand() {
        let mut q = queue(3);
        q.repeat = Repeat::One;
        assert_eq!(q.following().map(|e| e.token), Some(token_of(&q, 0)));
        assert_eq!(q.step(1, true), Some(1));
        assert_eq!(q.step(-1, true), Some(2), "by hand, the list wraps around");
    }

    #[test]
    fn repeat_one_on_a_single_track_keeps_that_track() {
        let mut q = queue(1);
        q.repeat = Repeat::One;
        assert_eq!(q.following().map(|e| e.token), Some(token_of(&q, 0)));
    }

    #[test]
    fn shuffle_visits_every_track_once_and_starts_with_the_current() {
        let mut q = queue(12);
        q.set_seed(42);
        q.current = Some(4);
        q.shuffle = true;
        q.reorder();
        let mut walked: Vec<u64> = Vec::new();
        loop {
            let token = q.current_entry().expect("current").token;
            if walked.contains(&token) {
                break;
            }
            walked.push(token);
            match q.step(1, true) {
                Some(i) => q.current = Some(i),
                None => break,
            }
        }
        assert_eq!(walked.len(), 12, "each track is reached exactly once");
        assert_eq!(walked[0], token_of(&q, 4), "the current track comes first");
    }

    #[test]
    fn shuffle_keeps_the_current_track_as_the_next_one_after_reorder() {
        let mut q = queue(5);
        q.set_seed(9);
        q.current = Some(2);
        q.shuffle = true;
        q.reorder();
        q.reorder();
        let first = token_of(&q, 2);
        assert_eq!(q.current_entry().map(|e| e.token), Some(first));
    }

    #[test]
    fn turning_shuffle_off_restores_the_queue_order() {
        let mut q = queue(5);
        q.set_seed(7);
        q.current = Some(2);
        q.shuffle = true;
        q.reorder();
        q.shuffle = false;
        q.reorder();
        assert_eq!(q.step(1, false), Some(3));
        assert_eq!(q.step(-1, false), Some(1));
    }

    #[test]
    fn insert_at_the_end_when_not_asked_for_next() {
        let mut q = queue(2);
        q.insert(songs(8..=9), false);
        assert_eq!(titles(&q), ["Song 1", "Song 2", "Song 8", "Song 9"]);
        assert_eq!(q.current, Some(0));
    }

    #[test]
    fn insert_next_plays_right_after_the_current_track_even_when_shuffled() {
        let mut q = queue(4);
        q.set_seed(3);
        q.current = Some(1);
        q.shuffle = true;
        q.reorder();
        q.insert(songs(9..=9), true);
        assert_eq!(
            q.following().map(|e| e.song.title.clone()).as_deref(),
            Some("Song 9")
        );
    }

    #[test]
    fn insert_next_without_a_current_track_goes_to_the_end() {
        let mut q = Queue::default();
        q.insert(songs(1..=1), true);
        q.insert(songs(2..=2), true);
        assert_eq!(titles(&q), ["Song 1", "Song 2"]);
    }

    #[test]
    fn removing_an_earlier_track_keeps_the_current_one() {
        let mut q = queue(3);
        q.current = Some(2);
        assert!(!q.remove(0));
        assert_eq!(q.current, Some(1));
        assert_eq!(title_of_current(&q).as_deref(), Some("Song 3"));
    }

    #[test]
    fn removing_a_later_track_keeps_the_current_index() {
        let mut q = queue(3);
        assert!(!q.remove(2));
        assert_eq!(q.current, Some(0));
        assert_eq!(q.entries.len(), 2);
    }

    #[test]
    fn removing_the_current_track_moves_to_the_one_that_would_follow() {
        let mut q = queue(3);
        q.current = Some(1);
        assert!(q.remove(1));
        assert_eq!(title_of_current(&q).as_deref(), Some("Song 3"));
    }

    #[test]
    fn removing_the_last_current_track_leaves_no_current() {
        let mut q = queue(2);
        q.current = Some(1);
        assert!(q.remove(1));
        assert_eq!(q.current, None);
    }

    #[test]
    fn removing_the_only_track_with_repeat_all_leaves_no_current() {
        let mut q = queue(1);
        q.repeat = Repeat::All;
        assert!(q.remove(0));
        assert_eq!(q.current, None);
        assert!(q.entries.is_empty());
    }

    #[test]
    fn removing_out_of_range_changes_nothing() {
        let mut q = queue(2);
        assert!(!q.remove(9));
        assert_eq!(q.entries.len(), 2);
        assert_eq!(q.current, Some(0));
    }

    #[test]
    fn removed_tracks_never_come_back_in_the_order() {
        let mut q = queue(3);
        q.repeat = Repeat::All;
        assert!(!q.remove(2));
        for _ in 0..4 {
            let next = q.step(1, true).expect("some track");
            assert!(next < 2, "index {next} refers to a removed track");
            q.current = Some(next);
        }
    }

    #[test]
    fn broken_tracks_are_passed_over_by_automatic_advance() {
        let mut q = queue(3);
        q.mark_broken(token_of(&q, 1));
        assert_eq!(q.step(1, false), Some(2));
        q.clear_broken();
        assert_eq!(q.step(1, false), Some(1));
    }

    #[test]
    fn broken_tracks_are_passed_over_by_hand_too() {
        let mut q = queue(3);
        q.mark_broken(token_of(&q, 1));
        assert_eq!(q.step(1, true), Some(2));
    }

    #[test]
    fn previous_skips_broken_tracks_and_wraps_with_repeat_all() {
        let mut q = queue(3);
        q.repeat = Repeat::All;
        q.mark_broken(token_of(&q, 2));
        assert_eq!(q.step(-1, false), Some(1));
    }

    #[test]
    fn when_everything_else_is_broken_only_the_current_track_can_repeat() {
        let mut q = queue(3);
        q.repeat = Repeat::All;
        q.mark_broken(token_of(&q, 1));
        q.mark_broken(token_of(&q, 2));
        assert_eq!(q.step(1, false), Some(0));
        q.mark_broken(token_of(&q, 0));
        assert_eq!(q.step(1, false), None);
    }

    #[test]
    fn repeat_one_ignores_broken_marks_for_automatic_advance() {
        let mut q = queue(2);
        q.repeat = Repeat::One;
        q.mark_broken(token_of(&q, 0));
        assert_eq!(q.following().map(|e| e.token), Some(token_of(&q, 0)));
    }
}

// ---------------------------------------------------------------- navigation and loading

#[test]
fn init_fetches_the_first_section_and_loads_it() {
    let mut state = State::default();
    let fx = send(&mut state, Msg::Init);
    assert_eq!(fetches(&fx), vec![(1, Request::Artists)]);
    assert_eq!(state.section, Section::Artists);
    assert!(matches!(
        state.page().map(|p| &p.content),
        Some(Load::Loading)
    ));
    answer_all(&mut state, &fx);
    match &state.page().expect("page").content {
        Load::Ready(Items::Artists(list)) => assert_eq!(list.len(), 3),
        other => panic!("expected artists, got {other:?}"),
    }
}

#[test]
fn switching_to_a_section_fetches_once_and_then_keeps_it() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    assert_eq!(fetches(&fx), vec![(2, Request::Albums { offset: 0 })]);
    answer_all(&mut state, &fx);
    let again = act(&mut state, Action::Go(Section::Albums));
    assert!(
        fetches(&again).is_empty(),
        "a loaded section is not fetched again"
    );
}

#[test]
fn going_to_the_random_section_again_fetches_new_songs() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Random));
    answer_all(&mut state, &fx);
    let again = act(&mut state, Action::Go(Section::Random));
    assert_eq!(fetches(&again), vec![(3, Request::Random)]);
}

#[test]
fn the_queue_section_never_fetches() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Queue));
    assert!(fetches(&fx).is_empty());
    assert_eq!(state.section, Section::Queue);
}

#[test]
fn a_reply_for_a_page_that_was_replaced_is_dropped() {
    let mut state = library();
    let first = act(&mut state, Action::Go(Section::Random));
    let (old, _) = fetches(&first)[0].clone();
    // Going to the same section again reloads it: the old request is stale now.
    let second = act(&mut state, Action::Go(Section::Random));
    let (new, _) = fetches(&second)[0].clone();
    assert!(new > old);
    send(&mut state, Msg::Loaded(old, Ok(answer(&Request::Random))));
    assert!(matches!(
        state.page().map(|p| &p.content),
        Some(Load::Loading)
    ));
    send(&mut state, Msg::Loaded(new, Ok(answer(&Request::Random))));
    assert!(matches!(
        state.page().map(|p| &p.content),
        Some(Load::Ready(_))
    ));
}

#[test]
fn a_failed_first_load_shows_the_error_and_enter_retries() {
    let mut state = State::default();
    let fx = send(&mut state, Msg::Init);
    let (generation, _) = fetches(&fx)[0].clone();
    send(&mut state, Msg::Loaded(generation, Err("offline".into())));
    assert!(matches!(
        state.page().map(|p| &p.content),
        Some(Load::Failed(e)) if e == "offline"
    ));
    let retry = act(&mut state, Action::Enter);
    assert_eq!(fetches(&retry).len(), 1);
    assert!(matches!(
        state.page().map(|p| &p.content),
        Some(Load::Loading)
    ));
    answer_all(&mut state, &retry);
    assert!(matches!(
        state.page().map(|p| &p.content),
        Some(Load::Ready(_))
    ));
}

#[test]
fn enter_on_loading_content_does_nothing() {
    let mut state = State::default();
    send(&mut state, Msg::Init);
    assert!(act(&mut state, Action::Enter).is_empty());
}

#[test]
fn entering_an_artist_opens_its_albums_and_back_closes_them() {
    let mut state = library();
    act(&mut state, Action::Down);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(
        fetches(&fx),
        vec![(2, Request::ArtistAlbums(ArtistId("ar2".into())))]
    );
    assert_eq!(state.stacks[Section::Artists.index()].len(), 2);
    answer_all(&mut state, &fx);
    assert!(matches!(
        state.page().map(|p| &p.content),
        Some(Load::Ready(Items::Albums(list))) if list.len() == 2
    ));
    let back = act(&mut state, Action::Back);
    assert!(back.is_empty());
    assert_eq!(state.stacks[Section::Artists.index()].len(), 1);
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn a_breadcrumb_click_goes_back_to_that_level() {
    let mut state = library();
    act(&mut state, Action::Down);
    let fx = act(&mut state, Action::Enter);
    answer_all(&mut state, &fx);
    assert_eq!(state.stacks[Section::Artists.index()].len(), 2);
    // The artist level is the last one: clicking it changes nothing.
    act(&mut state, Action::Crumb(1));
    assert_eq!(state.stacks[Section::Artists.index()].len(), 2);
    assert_eq!(state.focus, Focus::List);
    // The root closes the artist.
    act(&mut state, Action::Crumb(0));
    assert_eq!(state.stacks[Section::Artists.index()].len(), 1);
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn back_at_the_root_of_a_visible_sidebar_moves_focus_to_the_sidebar() {
    let mut state = library();
    act(&mut state, Action::Back);
    assert_eq!(state.focus, Focus::Sidebar);
}

#[test]
fn back_at_the_root_with_the_sidebar_hidden_stays_put() {
    let mut state = library();
    state.hide_sidebar = true;
    act(&mut state, Action::Back);
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn back_closes_things_in_order_help_ambient_full_then_now() {
    let mut state = library();
    state.help = true;
    state.ambient = true;
    state.full = true;
    state.focus = Focus::Now;
    act(&mut state, Action::Back);
    assert!(!state.help);
    act(&mut state, Action::Back);
    assert!(!state.ambient);
    act(&mut state, Action::Back);
    assert!(!state.full);
    act(&mut state, Action::Back);
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn enter_on_the_sidebar_moves_into_the_list_and_on_now_opens_full_view() {
    let mut state = library();
    state.focus = Focus::Sidebar;
    act(&mut state, Action::Enter);
    assert_eq!(state.focus, Focus::List);
    state.focus = Focus::Now;
    act(&mut state, Action::Enter);
    assert!(state.full);
}

#[test]
fn going_to_a_section_leaves_full_view_and_focuses_the_list() {
    let mut state = library();
    state.full = true;
    state.focus = Focus::Sidebar;
    act(&mut state, Action::Go(Section::Playlists));
    assert!(!state.full);
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn going_to_the_same_section_truncates_the_stack_to_its_root() {
    let mut state = library();
    let fx = act(&mut state, Action::Enter);
    answer_all(&mut state, &fx);
    assert_eq!(state.stacks[Section::Artists.index()].len(), 2);
    act(&mut state, Action::Go(Section::Artists));
    assert_eq!(state.stacks[Section::Artists.index()].len(), 1);
}

#[test]
fn sidebar_moves_switch_sections_and_stay_in_range() {
    let mut state = library();
    state.focus = Focus::Sidebar;
    act(&mut state, Action::Up);
    assert_eq!(state.section, Section::Artists);
    for _ in 0..10 {
        act(&mut state, Action::Down);
    }
    assert_eq!(state.section, Section::Favorites);
    act(&mut state, Action::Top);
    assert_eq!(state.section, Section::Artists);
    act(&mut state, Action::Bottom);
    assert_eq!(state.section, Section::Favorites);
}

#[test]
fn select_on_the_sidebar_switches_and_ignores_a_bad_index() {
    let mut state = library();
    act(&mut state, Action::Select(Focus::Sidebar, 1));
    assert_eq!(state.section, Section::Albums);
    assert_eq!(state.focus, Focus::Sidebar);
    act(&mut state, Action::Select(Focus::Sidebar, 42));
    assert_eq!(state.section, Section::Albums);
}

#[test]
fn select_on_the_now_panel_only_focuses_it() {
    let mut state = library();
    act(&mut state, Action::Select(Focus::Now, 0));
    assert_eq!(state.focus, Focus::Now);
    assert!(!state.full);
}

#[test]
fn focus_cycles_over_visible_panels_only() {
    let mut state = library();
    state.now_visible = true;
    state.focus = Focus::Sidebar;
    act(&mut state, Action::FocusNext);
    assert_eq!(state.focus, Focus::List);
    act(&mut state, Action::FocusNext);
    assert_eq!(state.focus, Focus::Now);
    act(&mut state, Action::FocusNext);
    assert_eq!(state.focus, Focus::Sidebar);
    act(&mut state, Action::FocusPrev);
    assert_eq!(state.focus, Focus::Now);
}

#[test]
fn focus_skips_a_hidden_sidebar_and_a_hidden_now_panel() {
    let mut state = library();
    state.hide_sidebar = true;
    state.now_visible = false;
    state.focus = Focus::List;
    act(&mut state, Action::FocusNext);
    assert_eq!(state.focus, Focus::List);
    act(&mut state, Action::FocusPrev);
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn a_hidden_focused_panel_hands_the_focus_on() {
    let mut state = library();
    state.now_visible = false;
    state.focus = Focus::Now;
    act(&mut state, Action::FocusNext);
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn hiding_the_sidebar_while_it_has_focus_moves_focus_to_the_list() {
    let mut state = library();
    state.focus = Focus::Sidebar;
    act(&mut state, Action::ToggleSidebar);
    assert!(state.hide_sidebar);
    assert_eq!(state.focus, Focus::List);
    act(&mut state, Action::ToggleSidebar);
    assert!(!state.hide_sidebar);
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn explicit_focus_quit_and_toggles() {
    let mut state = library();
    act(&mut state, Action::Focus(Focus::Now));
    assert_eq!(state.focus, Focus::Now);
    act(&mut state, Action::ToggleStage);
    assert!(state.hide_stage);
    act(&mut state, Action::ToggleStage);
    assert!(!state.hide_stage);
    act(&mut state, Action::FullScreen);
    assert!(state.full);
    act(&mut state, Action::FullScreen);
    assert!(!state.full);
    act(&mut state, Action::ToggleCover);
    assert!(state.hide_cover);
    act(&mut state, Action::Help);
    assert!(state.help);
    let fx = act(&mut state, Action::Quit);
    assert!(state.quit);
    assert!(has(&fx, |e| matches!(e, Effect::Stop)));
}

#[test]
fn ambient_mode_blocks_navigation_but_not_playback_and_clears_help() {
    let mut state = playing();
    state.help = true;
    act(&mut state, Action::Ambient);
    assert!(state.ambient);
    assert!(!state.help);
    assert!(act(&mut state, Action::Go(Section::Albums)).is_empty());
    assert_eq!(state.section, Section::Artists);
    assert!(act(&mut state, Action::Down).is_empty());
    assert!(act(&mut state, Action::Search).is_empty());
    assert!(!state.typing);
    let fx = act(&mut state, Action::PlayPause);
    assert!(has(&fx, |e| matches!(e, Effect::Pause)));
    act(&mut state, Action::Ambient);
    assert!(!state.ambient);
}

#[test]
fn cycling_motion_and_visualiser_goes_round() {
    let mut state = library();
    assert_eq!(state.motion, Motion::Full);
    act(&mut state, Action::CycleMotion);
    assert_eq!(state.motion, Motion::Reduced);
    assert_eq!(last_toast(&state), Some("Animaciones: reducidas"));
    act(&mut state, Action::CycleMotion);
    assert_eq!(state.motion, Motion::Off);
    act(&mut state, Action::CycleMotion);
    assert_eq!(state.motion, Motion::Full);
    assert_eq!(last_toast(&state), Some("Animaciones: completas"));

    let order: Vec<Viz> = (0..4)
        .map(|_| {
            act(&mut state, Action::CycleViz);
            state.viz
        })
        .collect();
    assert_eq!(
        order,
        vec![Viz::Mirror, Viz::Scope, Viz::Off, Viz::Spectrum]
    );
}

#[test]
fn toasts_are_capped_at_three_and_expire_after_four_seconds() {
    let mut state = State::default();
    for i in 0..5 {
        send(&mut state, Msg::Notice(format!("n{i}")));
    }
    let texts: Vec<&str> = state.toasts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["n2", "n3", "n4"]);
    tick(&mut state, 3_999);
    assert_eq!(state.toasts.len(), 3);
    tick(&mut state, 1);
    assert!(state.toasts.is_empty());
}

#[test]
fn status_from_the_player_fills_a_missing_duration_from_the_library() {
    let mut state = playing();
    state.status.duration = None;
    send(
        &mut state,
        Msg::Status(PlayerStatus {
            state: PlayState::Playing,
            duration: None,
            volume: 0.5,
            ..PlayerStatus::default()
        }),
    );
    assert_eq!(state.status.duration, Some(Duration::from_secs(200)));
    assert_eq!(state.status.volume, 0.5);
    send(
        &mut state,
        Msg::Status(PlayerStatus {
            duration: Some(Duration::from_secs(190)),
            ..PlayerStatus::default()
        }),
    );
    assert_eq!(state.status.duration, Some(Duration::from_secs(190)));
}

#[test]
fn player_status_is_stored_as_given() {
    let mut state = State::default();
    send(
        &mut state,
        Msg::Status(PlayerStatus {
            state: PlayState::Paused,
            position: Duration::from_secs(3),
            sample_rate: 44_100,
            ..PlayerStatus::default()
        }),
    );
    assert_eq!(state.status.state, PlayState::Paused);
    assert_eq!(state.status.position, Duration::from_secs(3));
    assert_eq!(state.status.sample_rate, 44_100);
}

// ---------------------------------------------------------------- albums paging

#[test]
fn a_full_album_page_allows_more_and_scrolling_near_the_end_fetches_the_next() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    let (generation, _) = fetches(&fx)[0].clone();
    send(
        &mut state,
        Msg::Loaded(generation, Ok(albums_page(1, ALBUM_PAGE))),
    );
    assert!(state.page().expect("page").more);
    state.page_rows = 10;
    let fx = act(&mut state, Action::Bottom);
    let next = fetches(&fx);
    assert_eq!(next.len(), 1, "the next page is requested");
    assert_eq!(next[0].1, Request::Albums { offset: ALBUM_PAGE });
    assert!(state.page().expect("page").loading_more);
    assert!(
        fetches(&act(&mut state, Action::Down)).is_empty(),
        "one request at a time"
    );
    send(&mut state, Msg::Loaded(next[0].0, Ok(albums_page(101, 5))));
    let page = state.page().expect("page");
    assert!(!page.more, "a short page is the last one");
    assert!(!page.loading_more);
    match &page.content {
        Load::Ready(Items::Albums(list)) => assert_eq!(list.len(), 105),
        other => panic!("expected albums, got {other:?}"),
    }
}

#[test]
fn a_failed_next_album_page_keeps_what_is_shown_and_warns() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    let (generation, _) = fetches(&fx)[0].clone();
    send(
        &mut state,
        Msg::Loaded(generation, Ok(albums_page(1, ALBUM_PAGE))),
    );
    state.page_rows = 10;
    let fx = act(&mut state, Action::Bottom);
    let (next, _) = fetches(&fx)[0].clone();
    send(&mut state, Msg::Loaded(next, Err("timeout".into())));
    let page = state.page().expect("page");
    assert!(!page.more);
    assert!(!page.loading_more);
    assert!(matches!(&page.content, Load::Ready(Items::Albums(l)) if l.len() == 100));
    assert_eq!(last_toast(&state), Some("timeout"));
}

#[test]
fn a_short_first_album_page_has_nothing_more() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    answer_all(&mut state, &fx);
    assert!(!state.page().expect("page").more);
}

#[test]
fn a_failed_first_album_page_shows_the_failure_without_a_toast() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    let (generation, _) = fetches(&fx)[0].clone();
    send(&mut state, Msg::Loaded(generation, Err("boom".into())));
    assert!(matches!(state.page().map(|p| &p.content), Some(Load::Failed(e)) if e == "boom"));
    assert!(state.toasts.is_empty());
}

// ---------------------------------------------------------------- queueing from the library

#[test]
fn appending_a_song_adds_one_track_at_the_end_and_says_so() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Random));
    answer_all(&mut state, &fx);
    let fx = act(&mut state, Action::Append);
    assert_eq!(state.queue.entries.len(), 1);
    assert_eq!(state.queue.entries[0].song.title, "Song 20");
    assert_eq!(last_toast(&state), Some("1 tema(s) al final de la cola"));
    assert_eq!(
        prepared(&fx),
        Some(None),
        "nothing plays yet, so nothing is prepared"
    );
}

#[test]
fn play_next_puts_songs_right_after_the_current_one() {
    let mut state = playing();
    let fx = act(&mut state, Action::Go(Section::Random));
    answer_all(&mut state, &fx);
    act(&mut state, Action::PlayNext);
    let fx = act(&mut state, Action::PlayNext);
    assert_eq!(state.queue.entries.len(), 5);
    assert_eq!(state.queue.entries[1].song.title, "Song 20");
    assert_eq!(state.queue.entries[2].song.title, "Song 20");
    assert_eq!(prepared(&fx), Some(Some(token_at(&state, 1))));
}

#[test]
fn appending_an_album_fetches_its_songs_and_queues_them_when_they_arrive() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    answer_all(&mut state, &fx);
    let fx = act(&mut state, Action::Append);
    let (generation, request) = fetches(&fx)[0].clone();
    assert_eq!(request, Request::AlbumSongs(AlbumId("al1".into())));
    assert!(
        state.queue.entries.is_empty(),
        "nothing queued before the reply"
    );
    let fx = send(
        &mut state,
        Msg::Loaded(generation, Ok(Items::Songs(songs(1..=3)))),
    );
    assert_eq!(state.queue.entries.len(), 3);
    assert!(prepared(&fx).is_some());
}

#[test]
fn appending_an_album_that_fails_to_load_shows_the_error() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    answer_all(&mut state, &fx);
    let fx = act(&mut state, Action::Append);
    let (generation, _) = fetches(&fx)[0].clone();
    send(&mut state, Msg::Loaded(generation, Err("gone".into())));
    assert!(state.queue.entries.is_empty());
    assert_eq!(last_toast(&state), Some("gone"));
}

#[test]
fn an_empty_album_adds_nothing_and_says_nothing() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    answer_all(&mut state, &fx);
    let fx = act(&mut state, Action::Append);
    let (generation, _) = fetches(&fx)[0].clone();
    send(
        &mut state,
        Msg::Loaded(generation, Ok(Items::Songs(Vec::new()))),
    );
    assert!(state.queue.entries.is_empty());
    assert!(state.toasts.is_empty());
}

#[test]
fn appending_a_playlist_queues_its_songs_and_artists_cannot_be_queued() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Playlists));
    answer_all(&mut state, &fx);
    let fx = act(&mut state, Action::Append);
    let (generation, request) = fetches(&fx)[0].clone();
    assert_eq!(request, Request::PlaylistSongs(PlaylistId("pl1".into())));
    send(
        &mut state,
        Msg::Loaded(generation, Ok(Items::Songs(songs(10..=11)))),
    );
    assert_eq!(state.queue.entries.len(), 2);
    let fx = act(&mut state, Action::Go(Section::Artists));
    assert!(fetches(&fx).is_empty());
    assert!(fetches(&act(&mut state, Action::PlayNext)).is_empty());
    assert_eq!(state.queue.entries.len(), 2);
}

#[test]
fn a_reply_to_an_add_is_used_even_if_the_user_moved_on() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    answer_all(&mut state, &fx);
    let fx = act(&mut state, Action::PlayNext);
    let (generation, _) = fetches(&fx)[0].clone();
    act(&mut state, Action::Go(Section::Random));
    send(
        &mut state,
        Msg::Loaded(generation, Ok(Items::Songs(songs(1..=2)))),
    );
    assert_eq!(state.queue.entries.len(), 2);
}

// ---------------------------------------------------------------- searching

#[test]
fn typing_waits_for_the_debounce_then_searches_the_trimmed_text() {
    let mut state = library();
    act(&mut state, Action::Search);
    assert!(state.typing);
    act(&mut state, Action::SearchChar(' '));
    act(&mut state, Action::SearchChar('a'));
    act(&mut state, Action::SearchChar('b'));
    assert_eq!(state.query, " ab");
    assert!(
        fetches(&tick(&mut state, 200)).is_empty(),
        "still waiting for the pause"
    );
    let fx = tick(&mut state, 60);
    assert_eq!(fetches(&fx).len(), 1);
    assert_eq!(fetches(&fx)[0].1, Request::Search("ab".into()));
    assert_eq!(state.search_due, None);
}

#[test]
fn a_search_shorter_than_two_characters_is_never_sent() {
    let mut state = library();
    act(&mut state, Action::Search);
    act(&mut state, Action::SearchChar('a'));
    assert!(fetches(&tick(&mut state, 1_000)).is_empty());
    assert!(
        state.stacks[0]
            .iter()
            .all(|p| !matches!(p.request, Request::Search(_)))
    );
}

#[test]
fn search_results_are_grouped_and_the_cursor_starts_on_a_row() {
    let mut state = library();
    let fx = search_for(&mut state, "ab");
    answer_all(&mut state, &fx);
    let page = state.page().expect("search page");
    assert_eq!(page.title, "Búsqueda «ab»");
    assert_eq!(page.cursor, 1, "the first row after the first header");
    let Load::Ready(items) = &page.content else {
        panic!("loaded")
    };
    // artists header + artist, albums header + album, songs header + 2 songs
    assert_eq!(items.len(), 7);
    assert!(matches!(items.row(0), Some(Row::Header(Text::Artists))));
    assert!(matches!(items.row(6), Some(Row::Song(s)) if s.title == "Song 2"));
    assert!(items.row(7).is_none());
}

#[test]
fn moving_over_search_headers_skips_them() {
    let mut state = library();
    let fx = search_for(&mut state, "ab");
    answer_all(&mut state, &fx);
    act(&mut state, Action::Up);
    assert_eq!(cursor(&state), 1, "the first header is never selected");
    act(&mut state, Action::Top);
    assert_eq!(cursor(&state), 1);
    act(&mut state, Action::Down);
    assert_eq!(cursor(&state), 3, "the album header at 2 is skipped");
    act(&mut state, Action::Down);
    assert_eq!(cursor(&state), 5, "the songs header at 4 is skipped");
    act(&mut state, Action::Bottom);
    assert_eq!(cursor(&state), 6);
}

#[test]
fn enter_on_a_search_song_plays_the_songs_of_the_results() {
    let mut state = library();
    let fx = search_for(&mut state, "ab");
    answer_all(&mut state, &fx);
    act(&mut state, Action::Bottom);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(state.queue.entries.len(), 2);
    assert_eq!(state.queue.current, Some(1));
    assert_eq!(plays(&fx), vec![token_at(&state, 1)]);
}

#[test]
fn backspace_below_the_minimum_clears_the_results_and_cancel_closes_the_box() {
    let mut state = library();
    act(&mut state, Action::Go(Section::Albums));
    let fx = search_for(&mut state, "ab");
    answer_all(&mut state, &fx);
    act(&mut state, Action::SearchBackspace);
    assert_eq!(state.query, "a");
    assert!(
        state.stacks[Section::Albums.index()]
            .iter()
            .all(|p| !matches!(p.request, Request::Search(_)))
    );
    act(&mut state, Action::SearchCancel);
    assert!(!state.typing);
    assert!(state.query.is_empty());
    assert_eq!(state.focus, Focus::List);
}

#[test]
fn searching_from_the_queue_goes_to_the_library_and_clearing_returns_to_the_queue() {
    let mut state = playing();
    act(&mut state, Action::Go(Section::Queue));
    let fx = search_for(&mut state, "ab");
    answer_all(&mut state, &fx);
    assert_eq!(state.section, Section::Artists);
    act(&mut state, Action::SearchCancel);
    assert_eq!(state.section, Section::Queue);
}

#[test]
fn submitting_runs_a_pending_search_and_leaving_the_box_keeps_the_text() {
    let mut state = library();
    act(&mut state, Action::Search);
    act(&mut state, Action::SearchChar('a'));
    act(&mut state, Action::SearchChar('b'));
    let fx = act(&mut state, Action::SearchSubmit);
    assert_eq!(fetches(&fx).len(), 1, "the pending search runs now");
    assert!(!state.typing);
    assert_eq!(state.focus, Focus::List);
    assert_eq!(state.query, "ab");
    act(&mut state, Action::Search);
    act(&mut state, Action::SearchBlur);
    assert!(!state.typing);
    assert_eq!(state.query, "ab");
}

#[test]
fn letters_and_backspace_are_ignored_outside_the_search_box() {
    let mut state = library();
    act(&mut state, Action::SearchChar('x'));
    act(&mut state, Action::SearchBackspace);
    assert!(state.query.is_empty());
    assert!(state.search_due.is_none());
}

#[test]
fn a_newer_search_replaces_the_older_one_and_its_late_reply_is_dropped() {
    let mut state = library();
    act(&mut state, Action::Search);
    act(&mut state, Action::SearchChar('a'));
    act(&mut state, Action::SearchChar('b'));
    let first = fetches(&tick(&mut state, 250))[0].0;
    act(&mut state, Action::SearchChar('c'));
    let second = fetches(&tick(&mut state, 250))[0].0;
    assert!(second > first);
    send(
        &mut state,
        Msg::Loaded(first, Ok(Items::Search(SearchResults::default()))),
    );
    assert!(matches!(
        state.page().map(|p| &p.content),
        Some(Load::Loading)
    ));
}

#[test]
fn a_new_search_replaces_the_previous_search_page() {
    let mut state = library();
    let fx = search_for(&mut state, "ab");
    answer_all(&mut state, &fx);
    let fx = search_for(&mut state, "c");
    answer_all(&mut state, &fx);
    let searches = state.stacks[0]
        .iter()
        .filter(|p| matches!(p.request, Request::Search(_)))
        .count();
    assert_eq!(searches, 1);
}

#[test]
fn a_search_with_no_results_has_no_rows() {
    let mut state = library();
    let fx = search_for(&mut state, "zz");
    let (generation, _) = fetches(&fx)[0].clone();
    send(
        &mut state,
        Msg::Loaded(generation, Ok(Items::Search(SearchResults::default()))),
    );
    let page = state.page().expect("page");
    let Load::Ready(items) = &page.content else {
        panic!("loaded")
    };
    assert!(items.is_empty());
    assert!(items.row(0).is_none());
}

// ---------------------------------------------------------------- playback

#[test]
fn play_pause_starts_from_the_current_track_then_toggles() {
    let mut state = State::default();
    state.queue.replace(songs(1..=2), 1);
    let fx = act(&mut state, Action::PlayPause);
    assert_eq!(plays(&fx), vec![token_at(&state, 1)]);
    assert_eq!(state.status.state, PlayState::Loading);
    assert_eq!(state.status.token, Some(token_at(&state, 1)));
    assert_eq!(state.status.duration, Some(Duration::from_secs(200)));
    assert!(prepared(&fx).is_some());
    state.status.state = PlayState::Playing;
    let fx = act(&mut state, Action::PlayPause);
    assert!(has(&fx, |e| matches!(e, Effect::Pause)));
    assert_eq!(state.status.state, PlayState::Paused);
    let fx = act(&mut state, Action::PlayPause);
    assert!(has(&fx, |e| matches!(e, Effect::Resume)));
    assert_eq!(state.status.state, PlayState::Playing);
}

#[test]
fn play_pause_with_an_empty_queue_does_nothing() {
    let mut state = State::default();
    assert!(act(&mut state, Action::PlayPause).is_empty());
    assert_eq!(state.status.state, PlayState::Stopped);
}

#[test]
fn play_and_pause_only_act_when_they_change_something() {
    let mut state = playing();
    assert!(act(&mut state, Action::Play).is_empty(), "already playing");
    let fx = act(&mut state, Action::Pause);
    assert!(has(&fx, |e| matches!(e, Effect::Pause)));
    assert!(act(&mut state, Action::Pause).is_empty(), "already paused");
    let fx = act(&mut state, Action::Play);
    assert!(has(&fx, |e| matches!(e, Effect::Resume)));
}

#[test]
fn stop_unloads_and_resets_the_position() {
    let mut state = playing();
    state.status.position = Duration::from_secs(42);
    let fx = act(&mut state, Action::Stop);
    assert!(has(&fx, |e| matches!(e, Effect::Stop)));
    assert_eq!(state.status.state, PlayState::Stopped);
    assert_eq!(state.status.token, None);
    assert_eq!(state.status.position, Duration::ZERO);
    assert!(act(&mut state, Action::Stop).is_empty());
}

#[test]
fn seeking_is_clamped_to_the_track() {
    let mut state = playing();
    state.status.position = Duration::from_secs(5);
    let fx = act(&mut state, Action::SeekBack);
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Seek(d) if *d == Duration::ZERO)
    ));
    state.status.position = Duration::from_secs(5);
    act(&mut state, Action::SeekForward);
    assert_eq!(state.status.position, Duration::from_secs(15));
    let fx = act(&mut state, Action::SeekTo(Duration::from_secs(900)));
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Seek(d) if *d == Duration::from_secs(199))
    ));
    act(&mut state, Action::SeekBy(-1_000_000_000_000));
    assert_eq!(state.status.position, Duration::ZERO);
    act(&mut state, Action::SeekBy(2_500_000));
    assert_eq!(state.status.position, Duration::from_micros(2_500_000));
}

#[test]
fn holding_the_forward_key_stays_on_the_song() {
    for playback in [PlayState::Playing, PlayState::Paused] {
        let mut state = playing();
        state.status.state = playback;
        for _ in 0..50 {
            act(&mut state, Action::SeekForward);
        }
        // The end itself would start the next song.
        assert_eq!(state.status.position, Duration::from_secs(199));
        assert_eq!(state.status.state, playback);
    }
}

#[test]
fn seeking_is_ignored_when_stopped() {
    let mut state = playing();
    state.status.state = PlayState::Stopped;
    assert!(act(&mut state, Action::SeekForward).is_empty());
    assert!(act(&mut state, Action::SeekRatio(0.5)).is_empty());
    assert!(act(&mut state, Action::SeekTo(Duration::from_secs(1))).is_empty());
}

#[test]
fn seek_ratio_maps_onto_the_duration_and_clamps_the_ratio() {
    let mut state = playing();
    let fx = act(&mut state, Action::SeekRatio(0.5));
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Seek(d) if *d == Duration::from_secs(100))
    ));
    let fx = act(&mut state, Action::SeekRatio(3.0));
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Seek(d) if *d == Duration::from_secs(199))
    ));
    let fx = act(&mut state, Action::SeekRatio(-1.0));
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Seek(d) if *d == Duration::ZERO)
    ));
}

#[test]
fn seek_ratio_without_a_known_duration_does_nothing() {
    let mut state = playing();
    state.status.duration = None;
    assert!(act(&mut state, Action::SeekRatio(0.5)).is_empty());
}

#[test]
fn a_nan_seek_ratio_is_ignored_instead_of_panicking() {
    let mut state = playing();
    assert!(act(&mut state, Action::SeekRatio(f32::NAN)).is_empty());
    assert_eq!(state.status.position, Duration::ZERO);
}

#[test]
fn volume_is_clamped_rounded_and_nan_is_ignored() {
    let mut state = playing();
    state.status.volume = 0.5;
    let fx = act(&mut state, Action::SetVolume(1.5));
    assert!(has(&fx, |e| matches!(e, Effect::Volume(v) if *v == 1.0)));
    let fx = act(&mut state, Action::SetVolume(0.333));
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Volume(v) if (*v - 0.33).abs() < 1e-6)
    ));
    assert!(act(&mut state, Action::SetVolume(f32::NAN)).is_empty());
    assert!((state.status.volume - 0.33).abs() < 1e-6);
}

#[test]
fn volume_steps_stop_at_the_limits() {
    let mut state = playing();
    state.status.volume = 0.98;
    act(&mut state, Action::VolumeUp);
    assert_eq!(state.status.volume, 1.0);
    act(&mut state, Action::VolumeUp);
    assert_eq!(state.status.volume, 1.0);
    state.status.volume = 0.02;
    act(&mut state, Action::VolumeDown);
    assert_eq!(state.status.volume, 0.0);
    act(&mut state, Action::VolumeDown);
    assert_eq!(state.status.volume, 0.0);
}

#[test]
fn next_and_previous_move_through_the_queue() {
    let mut state = playing();
    let fx = act(&mut state, Action::Next);
    assert_eq!(plays(&fx), vec![token_at(&state, 1)]);
    let fx = act(&mut state, Action::Next);
    assert_eq!(plays(&fx), vec![token_at(&state, 2)]);
    assert!(act(&mut state, Action::Next).is_empty(), "end of the queue");
    state.status.position = Duration::from_secs(1);
    let fx = act(&mut state, Action::Previous);
    assert_eq!(plays(&fx), vec![token_at(&state, 1)]);
}

#[test]
fn previous_restarts_a_track_that_has_played_for_a_while() {
    let mut state = playing();
    state.queue.current = Some(1);
    state.status.position = Duration::from_secs(30);
    let fx = act(&mut state, Action::Previous);
    assert!(plays(&fx).is_empty());
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Seek(d) if *d == Duration::ZERO)
    ));
    assert_eq!(state.queue.current, Some(1));
}

#[test]
fn previous_on_the_first_track_restarts_it() {
    let mut state = playing();
    let fx = act(&mut state, Action::Previous);
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Seek(d) if *d == Duration::ZERO)
    ));
}

#[test]
fn repeat_cycles_and_shuffle_toggles_and_the_prepared_track_follows_them() {
    let mut state = playing();
    let fx = act(&mut state, Action::Repeat);
    assert_eq!(state.queue.repeat, Repeat::All);
    assert_eq!(prepared(&fx), Some(Some(token_at(&state, 1))));
    act(&mut state, Action::Repeat);
    assert_eq!(state.queue.repeat, Repeat::One);
    let fx = act(&mut state, Action::Repeat);
    assert_eq!(state.queue.repeat, Repeat::Off);
    assert!(prepared(&fx).is_some());

    let fx = act(&mut state, Action::Shuffle);
    assert!(state.queue.shuffle);
    let next = state.queue.following().map(|e| e.token);
    assert_eq!(prepared(&fx), Some(next));
    act(&mut state, Action::Shuffle);
    assert!(!state.queue.shuffle);
}

#[test]
fn finishing_the_current_track_plays_the_next_and_stops_at_the_end() {
    let mut state = playing();
    let (t0, t1, t2) = (
        token_at(&state, 0),
        token_at(&state, 1),
        token_at(&state, 2),
    );
    let fx = send(&mut state, Msg::Player(PlayerEvent::Finished(t0)));
    assert_eq!(plays(&fx), vec![t1]);
    let fx = send(&mut state, Msg::Player(PlayerEvent::Finished(t1)));
    assert_eq!(plays(&fx), vec![t2]);
    let fx = send(&mut state, Msg::Player(PlayerEvent::Finished(t2)));
    assert!(has(&fx, |e| matches!(e, Effect::Stop)));
    assert_eq!(state.status.state, PlayState::Stopped);
}

#[test]
fn a_finished_event_for_another_track_is_ignored() {
    let mut state = playing();
    let fx = send(&mut state, Msg::Player(PlayerEvent::Finished(9_999)));
    assert!(plays(&fx).is_empty());
    assert!(!has(&fx, |e| matches!(e, Effect::Stop)));
    assert_eq!(state.queue.current, Some(0));
}

#[test]
fn repeat_one_replays_the_same_track_when_it_finishes() {
    let mut state = playing();
    state.queue.repeat = Repeat::One;
    let current = token_at(&state, 0);
    let fx = send(&mut state, Msg::Player(PlayerEvent::Finished(current)));
    assert_eq!(plays(&fx), vec![current]);
}

#[test]
fn started_moves_to_a_prepared_track_and_prepares_the_one_after() {
    let mut state = playing();
    let second = token_at(&state, 1);
    let fx = send(&mut state, Msg::Player(PlayerEvent::Started(second)));
    assert_eq!(state.queue.current, Some(1));
    assert_eq!(prepared(&fx), Some(Some(token_at(&state, 2))));
    assert!(plays(&fx).is_empty(), "nothing is loaded again");
    let fx = send(&mut state, Msg::Player(PlayerEvent::Started(9_999)));
    assert!(fx.is_empty());
    assert_eq!(state.queue.current, Some(1));
}

#[test]
fn a_failed_current_track_is_skipped_and_counts_as_a_failure() {
    let mut state = playing();
    let first = token_at(&state, 0);
    let fx = send(
        &mut state,
        Msg::Player(PlayerEvent::Failed(first, "decode".into())),
    );
    assert_eq!(plays(&fx), vec![token_at(&state, 1)]);
    assert_eq!(state.failures, 1);
    assert_eq!(last_toast(&state), Some("No se pudo reproducir: decode"));
}

#[test]
fn three_failures_in_a_row_stop_playback() {
    let mut state = playing();
    state.queue.replace(songs(1..=6), 0);
    state.status.state = PlayState::Playing;
    for expected_failures in 1..=2u8 {
        let token = current_token(&state).expect("current");
        let fx = send(
            &mut state,
            Msg::Player(PlayerEvent::Failed(token, "x".into())),
        );
        assert_eq!(plays(&fx).len(), 1, "the next track is tried");
        assert_eq!(state.failures, expected_failures);
    }
    let token = current_token(&state).expect("current");
    let fx = send(
        &mut state,
        Msg::Player(PlayerEvent::Failed(token, "x".into())),
    );
    assert!(plays(&fx).is_empty(), "the third failure is the limit");
    assert!(has(&fx, |e| matches!(e, Effect::Stop)));
    assert_eq!(state.status.state, PlayState::Stopped);
    assert_eq!(state.failures, 0, "the counter is reset after stopping");
}

#[test]
fn a_successful_start_resets_the_failure_count() {
    let mut state = playing();
    let first = token_at(&state, 0);
    send(
        &mut state,
        Msg::Player(PlayerEvent::Failed(first, "x".into())),
    );
    assert_eq!(state.failures, 1);
    let now = current_token(&state).expect("current");
    send(&mut state, Msg::Player(PlayerEvent::Started(now)));
    assert_eq!(state.failures, 0);
}

#[test]
fn a_failed_prepared_track_is_skipped_by_the_next_prepare() {
    let mut state = playing();
    let second = token_at(&state, 1);
    let fx = send(
        &mut state,
        Msg::Player(PlayerEvent::Failed(second, "bad".into())),
    );
    assert!(plays(&fx).is_empty(), "the current track keeps playing");
    assert_eq!(prepared(&fx), Some(Some(token_at(&state, 2))));
    assert_eq!(state.failures, 1);
    let first = token_at(&state, 0);
    let fx = send(&mut state, Msg::Player(PlayerEvent::Finished(first)));
    assert_eq!(
        plays(&fx),
        vec![token_at(&state, 2)],
        "the failed track is not played"
    );
}

#[test]
fn three_failed_prepared_tracks_leave_nothing_prepared() {
    let mut state = playing();
    state.queue.replace(songs(1..=6), 0);
    state.status.state = PlayState::Playing;
    let mut last = None;
    for i in 1..=3 {
        let token = token_at(&state, i);
        let fx = send(
            &mut state,
            Msg::Player(PlayerEvent::Failed(token, "x".into())),
        );
        last = prepared(&fx);
    }
    assert_eq!(last, Some(None), "after the limit nothing is prepared");
    let fx = act(&mut state, Action::Repeat);
    assert_eq!(prepared(&fx), Some(None), "nor after a change of the queue");
}

#[test]
fn a_failure_of_an_unrelated_track_only_warns() {
    let mut state = playing();
    let other = token_at(&state, 2);
    let fx = send(
        &mut state,
        Msg::Player(PlayerEvent::Failed(other, "x".into())),
    );
    assert!(fx.is_empty());
    assert_eq!(state.failures, 0);
    assert!(!state.toasts.is_empty());
}

#[test]
fn a_failed_track_on_an_empty_queue_is_only_reported() {
    let mut state = State::default();
    let fx = send(&mut state, Msg::Player(PlayerEvent::Failed(1, "x".into())));
    assert!(fx.is_empty());
}

#[test]
fn a_failure_at_the_end_of_the_queue_stops_and_resets() {
    let mut state = playing();
    state.queue.current = Some(2);
    let token = current_token(&state).expect("current");
    let fx = send(
        &mut state,
        Msg::Player(PlayerEvent::Failed(token, "x".into())),
    );
    assert!(has(&fx, |e| matches!(e, Effect::Stop)));
    assert_eq!(state.status.state, PlayState::Stopped);
    assert_eq!(state.failures, 0);
}

#[test]
fn removing_the_playing_track_plays_the_one_that_follows() {
    let mut state = playing();
    act(&mut state, Action::Go(Section::Queue));
    state.queue_cursor = 0;
    let fx = act(&mut state, Action::Remove);
    assert_eq!(plays(&fx), vec![token_at(&state, 0)]);
    assert_eq!(state.queue.entries.len(), 2);
}

#[test]
fn removing_the_last_playing_track_stops() {
    let mut state = State::default();
    state.queue.replace(songs(1..=1), 0);
    state.status.state = PlayState::Playing;
    state.section = Section::Queue;
    let fx = act(&mut state, Action::Remove);
    assert!(has(&fx, |e| matches!(e, Effect::Stop)));
    assert_eq!(state.status.state, PlayState::Stopped);
}

#[test]
fn removing_while_stopped_only_updates_the_queue() {
    let mut state = State::default();
    state.queue.replace(songs(1..=2), 0);
    state.section = Section::Queue;
    let fx = act(&mut state, Action::Remove);
    assert!(plays(&fx).is_empty());
    assert_eq!(state.queue.entries.len(), 1);
}

#[test]
fn remove_outside_the_queue_view_or_on_an_empty_queue_does_nothing() {
    let mut state = playing();
    assert!(act(&mut state, Action::Remove).is_empty());
    assert_eq!(state.queue.entries.len(), 3);
    let mut empty = State {
        section: Section::Queue,
        ..State::default()
    };
    assert!(act(&mut empty, Action::Remove).is_empty());
}

#[test]
fn the_queue_cursor_is_clamped_and_enter_plays_the_selected_row() {
    let mut state = playing();
    state.section = Section::Queue;
    act(&mut state, Action::Bottom);
    assert_eq!(state.queue_cursor, 2);
    act(&mut state, Action::Top);
    assert_eq!(state.queue_cursor, 0);
    act(&mut state, Action::Down);
    act(&mut state, Action::Down);
    act(&mut state, Action::Down);
    assert_eq!(state.queue_cursor, 2);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(plays(&fx), vec![token_at(&state, 2)]);
}

#[test]
fn enter_on_a_song_list_replaces_the_queue_from_that_song() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Random));
    answer_all(&mut state, &fx);
    act(&mut state, Action::Down);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(state.queue.entries.len(), 3);
    assert_eq!(state.queue.current, Some(1));
    assert_eq!(plays(&fx), vec![token_at(&state, 1)]);
}

#[test]
fn enter_on_an_album_opens_its_songs_on_the_stack() {
    let mut state = library();
    let fx = act(&mut state, Action::Go(Section::Albums));
    answer_all(&mut state, &fx);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(
        fetches(&fx)[0].1,
        Request::AlbumSongs(AlbumId("al1".into()))
    );
    assert_eq!(state.stacks[Section::Albums.index()].len(), 2);
}

#[test]
fn moving_the_cursor_on_a_loading_page_does_nothing() {
    let mut state = State::default();
    send(&mut state, Msg::Init);
    assert!(act(&mut state, Action::Down).is_empty());
    assert_eq!(cursor(&state), 0);
}

#[test]
fn scroll_and_select_move_the_cursor_of_the_list_without_effects() {
    let mut state = library();
    act(&mut state, Action::Select(Focus::List, 2));
    assert_eq!(cursor(&state), 2);
    act(&mut state, Action::Scroll(Focus::List, -1));
    assert_eq!(cursor(&state), 1);
    act(&mut state, Action::Scroll(Focus::Now, 1));
    assert_eq!(cursor(&state), 1);
    act(&mut state, Action::PageDown);
    assert_eq!(cursor(&state), 2);
}

#[test]
fn page_moves_use_the_visible_rows_with_a_minimum_of_one() {
    let mut state = library();
    state.page_rows = 0;
    act(&mut state, Action::PageDown);
    assert_eq!(cursor(&state), 1);
    act(&mut state, Action::PageUp);
    assert_eq!(cursor(&state), 0);
}

#[test]
fn the_now_playing_panel_does_not_scroll() {
    let mut state = library();
    state.focus = Focus::Now;
    act(&mut state, Action::Up);
    act(&mut state, Action::Down);
    assert_eq!(state.focus, Focus::Now);
    assert_eq!(cursor(&state), 0);
}

// ---------------------------------------------------------------- gallery

#[test]
fn gallery_selects_a_row_of_the_chosen_tab_and_closes() {
    let mut state = library();
    act(&mut state, Action::Gallery);
    state.gallery.as_mut().expect("gallery").len = [3, 2];
    for _ in 0..3 {
        act(&mut state, Action::Down);
    }
    assert_eq!(gallery(&state).cursor, [2, 0]);
    act(&mut state, Action::FocusNext);
    act(&mut state, Action::Down);
    act(&mut state, Action::Down);
    assert_eq!(gallery(&state).cursor, [2, 1]);
    let fx = act(&mut state, Action::Enter);
    assert!(has(&fx, |e| matches!(e, Effect::SelectArt(1, 1))));
    assert!(state.gallery.is_none());
}

#[test]
fn gallery_cursor_stays_inside_its_list_and_tabs_clamp() {
    let mut state = library();
    act(&mut state, Action::Gallery);
    state.gallery.as_mut().expect("gallery").len = [2, 0];
    act(&mut state, Action::Bottom);
    assert_eq!(gallery(&state).cursor, [1, 0]);
    act(&mut state, Action::PageDown);
    assert_eq!(gallery(&state).cursor, [1, 0]);
    act(&mut state, Action::PageUp);
    assert_eq!(gallery(&state).cursor, [0, 0]);
    act(&mut state, Action::Scroll(Focus::List, 5));
    assert_eq!(gallery(&state).cursor, [1, 0]);
    act(&mut state, Action::Select(Focus::List, 9));
    assert_eq!(gallery(&state).cursor, [1, 0]);
    act(&mut state, Action::Top);
    assert_eq!(gallery(&state).cursor, [0, 0]);
    act(&mut state, Action::GalleryTab(7));
    assert_eq!(gallery(&state).tab, 1);
    act(&mut state, Action::Up);
    assert_eq!(
        gallery(&state).cursor,
        [0, 0],
        "an empty tab keeps the cursor at 0"
    );
    act(&mut state, Action::GalleryTab(0));
    assert_eq!(gallery(&state).tab, 0);
}

#[test]
fn gallery_lets_playback_keys_through_and_closes_on_back_or_its_key() {
    let mut state = playing();
    act(&mut state, Action::Gallery);
    let fx = act(&mut state, Action::PlayPause);
    assert!(
        has(&fx, |e| matches!(e, Effect::Pause)),
        "playback keys still work"
    );
    act(&mut state, Action::Back);
    assert!(state.gallery.is_none());
    act(&mut state, Action::Gallery);
    act(&mut state, Action::Gallery);
    assert!(state.gallery.is_none());
}

#[test]
fn gallery_closes_when_the_view_changes_and_the_change_still_happens() {
    let mut state = library();
    act(&mut state, Action::Gallery);
    act(&mut state, Action::Help);
    assert!(state.gallery.is_none());
    assert!(state.help);
    act(&mut state, Action::Gallery);
    act(&mut state, Action::Go(Section::Albums));
    assert!(state.gallery.is_none());
    assert_eq!(state.section, Section::Albums);
}

#[test]
fn gallery_shuffle_art_stays_open_and_the_gallery_key_closes_it() {
    let mut state = library();
    act(&mut state, Action::Gallery);
    let fx = act(&mut state, Action::ShuffleArt);
    assert!(has(&fx, |e| matches!(e, Effect::ShuffleArt)));
    assert!(state.gallery.is_some());
    let fx = act(&mut state, Action::Gallery);
    assert!(fx.is_empty());
    assert!(state.gallery.is_none());
    act(&mut state, Action::Gallery);
    act(&mut state, Action::FocusPrev);
    assert_eq!(gallery(&state).tab, 1);
}

#[test]
fn gallery_closes_on_fullscreen_and_ambient() {
    let mut state = library();
    act(&mut state, Action::Gallery);
    act(&mut state, Action::FullScreen);
    assert!(state.gallery.is_none());
    assert!(state.full);
    act(&mut state, Action::Gallery);
    act(&mut state, Action::Ambient);
    assert!(state.gallery.is_none());
    assert!(state.ambient);
}

#[test]
fn gallery_swallows_list_actions_and_focus_changes() {
    let mut state = library();
    act(&mut state, Action::Gallery);
    let section = state.section;
    assert!(act(&mut state, Action::Append).is_empty());
    assert!(act(&mut state, Action::PlayNext).is_empty());
    assert!(act(&mut state, Action::Remove).is_empty());
    act(&mut state, Action::Focus(Focus::Now));
    assert_eq!(state.focus, Focus::List);
    assert_eq!(state.section, section);
    assert!(state.gallery.is_some());
}

// ---------------------------------------------------------------- settings

#[test]
fn settings_round_trip_through_the_state() {
    let saved = Settings {
        volume: 0.4,
        shuffle: true,
        repeat: Repeat::One,
        hide_sidebar: true,
        hide_stage: true,
        hide_cover: true,
        hide_words: true,
        viz: Viz::Scope,
        motion: Motion::Reduced,
        character: Some("fox".into()),
        scene: None,
        browse: tuisonic_domain::Browse::Folders,
        chosen_browse: Some(tuisonic_domain::Browse::Folders),
        hidden_folders: ["m2".to_string()].into(),
        theme: Some("latte".into()),
        replaygain: tuisonic_domain::GainMode::Album,
        chosen_replaygain: Some(tuisonic_domain::GainMode::Album),
        scrobble: true,
        chosen_scrobble: Some(true),
    };
    let mut state = State::default();
    state.apply(&saved);
    assert_eq!(state.status.volume, 0.4);
    assert!(state.queue.shuffle);
    assert_eq!(state.queue.repeat, Repeat::One);
    assert!(state.hide_sidebar && state.hide_stage && state.hide_cover && state.hide_words);
    assert_eq!(state.viz, Viz::Scope);
    assert_eq!(state.motion, Motion::Reduced);
    assert_eq!(
        state.settings([saved.character.clone(), saved.scene.clone()]),
        saved
    );
}

#[test]
fn default_settings_describe_a_fresh_start() {
    let settings = State::default().settings([None, None]);
    assert_eq!(settings, Settings::default());
    assert_eq!(settings.viz, Viz::Spectrum);
    assert_eq!(settings.motion, Motion::Full);
    assert_eq!(settings.repeat, Repeat::Off);
}

#[test]
fn album_page_size_is_a_hundred() {
    assert_eq!(ALBUM_PAGE, 100);
}

// ---------------------------------------------------------------- random sessions

/// Small deterministic generator, so that the random sessions are the same on every run.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }
}

fn random_action(rng: &mut Lcg) -> Action {
    use Section::{Albums, Artists, Playlists, Queue as QueueSection, Random};
    let all = [
        Action::Up,
        Action::Down,
        Action::Top,
        Action::Bottom,
        Action::PageDown,
        Action::PageUp,
        Action::Back,
        Action::Enter,
        Action::FocusNext,
        Action::FocusPrev,
        Action::Go(Artists),
        Action::Go(Albums),
        Action::Go(Random),
        Action::Go(Playlists),
        Action::Go(QueueSection),
        Action::PlayPause,
        Action::Next,
        Action::Previous,
        Action::SeekBack,
        Action::SeekForward,
        Action::VolumeDown,
        Action::VolumeUp,
        Action::Shuffle,
        Action::Repeat,
        Action::Append,
        Action::PlayNext,
        Action::Remove,
        Action::Search,
        Action::SearchBlur,
        Action::ToggleSidebar,
        Action::ToggleStage,
        Action::Ambient,
        Action::Gallery,
        Action::GalleryTab(1),
        Action::ShuffleArt,
        Action::CycleViz,
        Action::CycleMotion,
        Action::FullScreen,
        Action::ToggleCover,
        Action::Help,
        Action::Focus(Focus::Now),
        Action::Select(Focus::List, 2),
        Action::Scroll(Focus::List, -3),
        Action::SeekRatio(0.4),
        Action::SeekRatio(f32::NAN),
        Action::SeekBy(-7_000_000),
        Action::SeekTo(Duration::from_secs(30)),
        Action::SetVolume(f32::NAN),
        Action::SetVolume(0.7),
        Action::SearchChar('a'),
        Action::SearchChar('b'),
        Action::SearchBackspace,
        Action::SearchSubmit,
        Action::SearchCancel,
        Action::Play,
        Action::Pause,
        Action::Stop,
    ];
    all[rng.below(all.len())]
}

/// The track the player will move to by itself, as the player sees it.
fn player_next(state: &State) -> Option<u64> {
    if state.failures >= 3 || state.status.state == PlayState::Stopped {
        return None;
    }
    state.queue.following().map(|e| e.token)
}

/// Runs long random sessions and checks what must always hold: the prepared
/// track is the one that plays next, indexes are valid, and a stopped player
/// has no token.
#[test]
fn random_sessions_keep_the_prepared_track_in_step_with_the_queue() {
    for seed in 1..=20u64 {
        let mut rng = Lcg(seed);
        let mut state = library();
        let mut tracked: Option<u64> = None;
        for step in 0..1_500 {
            let msg = match rng.below(10) {
                0..=5 => Msg::Action(random_action(&mut rng)),
                6 => Msg::Tick(Duration::from_millis(50 + rng.below(400) as u64)),
                7 => match current_token(&state) {
                    Some(t) => Msg::Player(PlayerEvent::Finished(t)),
                    None => Msg::Notice("idle".into()),
                },
                8 => {
                    let t = state
                        .queue
                        .entries
                        .get(rng.below(state.queue.entries.len().max(1)))
                        .map_or(u64::MAX, |e| e.token);
                    if rng.below(3) == 0 {
                        Msg::Player(PlayerEvent::Failed(t, "bad".into()))
                    } else {
                        Msg::Player(PlayerEvent::Started(t))
                    }
                }
                _ => Msg::Status(PlayerStatus {
                    // The player reports what the app asked for, plus a position.
                    state: state.status.state,
                    position: Duration::from_secs(rng.below(180) as u64),
                    ..PlayerStatus::default()
                }),
            };
            let described = format!("{msg:?}");
            let fx = send(&mut state, msg);
            if let Some(p) = prepared(&fx) {
                tracked = p;
            }
            for effect in &fx {
                // Some answers never come: those requests are simply dropped.
                if let Effect::Fetch(generation, request) = effect
                    && rng.below(4) != 0
                {
                    let replies = send(&mut state, Msg::Loaded(*generation, Ok(answer(request))));
                    if let Some(p) = prepared(&replies) {
                        tracked = p;
                    }
                }
            }
            assert_eq!(
                tracked,
                player_next(&state),
                "seed {seed}, step {step}: the prepared track is out of step after {described}"
            );
            if let Some(i) = state.queue.current {
                assert!(i < state.queue.entries.len(), "seed {seed}, step {step}");
            }
            if state.status.state == PlayState::Stopped {
                assert_eq!(state.status.token, None, "seed {seed}, step {step}");
            }
        }
    }
}

// ---------------------------------------------------------------- folders

/// Toggles into folders mode and answers until the top level is shown.
fn in_folders() -> State {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    let fx = answer_all(&mut state, &fx);
    answer_all(&mut state, &fx);
    state
}

#[test]
fn toggling_reloads_the_library_from_the_new_root() {
    let mut state = State::default();
    let fx = send(&mut state, Msg::Init);
    answer_all(&mut state, &fx);
    act(&mut state, Action::Go(Section::Albums));

    let fx = act(&mut state, Action::ToggleBrowse);
    assert_eq!(state.browse, Browse::Folders);
    assert_eq!(state.section, Section::Artists);
    assert_eq!(fetches(&fx)[0].1, Request::MusicFolders);
    assert_eq!(state.page().map(|p| p.title.as_str()), Some("Carpetas"));
    assert_eq!(state.toasts[0].text, "Navegar por carpetas");

    let fx = act(&mut state, Action::ToggleBrowse);
    assert_eq!(state.browse, Browse::Tags);
    assert_eq!(fetches(&fx)[0].1, Request::Artists);
    assert_eq!(state.stacks[0].len(), 1);
    assert_eq!(state.toasts[1].text, "Navegar por etiquetas");
}

#[test]
fn folders_are_entered_played_and_left() {
    let mut state = in_folders();
    let fx = act(&mut state, Action::Enter);
    assert_eq!(fetches(&fx)[0].1, Request::Directory(FolderId("d1".into())));
    answer_all(&mut state, &fx);

    // The songs come after the subfolders.
    act(&mut state, Action::Bottom);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(plays(&fx).len(), 1);
    assert_eq!(state.queue.current, Some(1));
    assert_eq!(state.queue.entries.len(), 2);

    act(&mut state, Action::Back);
    assert_eq!(state.stacks[0].len(), 1);
    assert_eq!(state.page().map(|p| p.title.as_str()), Some("Carpetas"));
}

#[test]
fn a_lone_music_folder_is_the_top_level() {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    let fx = answer_all(&mut state, &fx);
    let index = Request::FolderIndex(MusicFolderId("m1".into()));
    assert_eq!(fetches(&fx)[0].1, index);
    answer_all(&mut state, &fx);
    assert_eq!(state.page().map(|p| &p.request), Some(&index));

    let fx = act(&mut state, Action::Back);
    assert!(fetches(&fx).is_empty());
    assert_eq!(state.stacks[0].len(), 1);
    assert_eq!(state.focus, Focus::Sidebar);
}

fn roots(ids: &[&str]) -> Items {
    Items::MusicFolders(
        ids.iter()
            .map(|id| MusicFolder {
                id: MusicFolderId((*id).into()),
                name: (*id).into(),
            })
            .collect(),
    )
}

/// Answers the only fetch in `fx` with these roots.
fn reply_roots(state: &mut State, fx: &[Effect], ids: &[&str]) -> Vec<Effect> {
    let (generation, request) = fetches(fx)[0].clone();
    assert_eq!(request, Request::MusicFolders);
    send(state, Msg::Loaded(generation, Ok(roots(ids))))
}

/// The rows on screen: switches as `[x] name`, then folders and songs.
fn rows(state: &State) -> Vec<String> {
    let Some(Load::Ready(items)) = state.page().map(|p| &p.content) else {
        panic!("no rows on screen");
    };
    // Every index below `len` must have a row: a count that is too high shows.
    (0..items.len())
        .map(|i| items.row(i).expect("a row for every index below len"))
        .map(|row| match row {
            Row::Switch(s) if s.shown => format!("[x] {}", s.root.name),
            Row::Switch(s) => format!("[ ] {}", s.root.name),
            Row::Folder(f) => format!("{}/", f.name),
            Row::Song(s) => s.title.clone(),
            Row::Header(text) => format!("({})", text.get(state.lang)),
            Row::Group(artist, _) => format!("{artist}/"),
            Row::Failed(e) => format!("!{e}"),
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

fn at(state: &State) -> usize {
    state.page().unwrap().cursor
}

fn ids(of: &[&str]) -> Vec<MusicFolderId> {
    of.iter().map(|id| MusicFolderId((*id).into())).collect()
}

fn merged_of(shown: &[&str], hidden: &[&str]) -> Request {
    Request::FolderRoots {
        shown: ids(shown),
        hidden: ids(hidden),
    }
}

fn named(id: &str, name: &str) -> tuisonic_domain::Folder {
    tuisonic_domain::Folder {
        id: FolderId(id.into()),
        name: name.into(),
        ..folder(1)
    }
}

/// Answers the only fetch in `fx` with these folders and songs.
fn reply_contents(state: &mut State, fx: &[Effect], folders: &[&str], songs: &[u32]) {
    let (generation, _) = fetches(fx)[0].clone();
    let found = Directory {
        folders: folders.iter().map(|n| named(n, n)).collect(),
        songs: songs.iter().map(|n| song(*n)).collect(),
        ..Default::default()
    }
    .grouped();
    send(state, Msg::Loaded(generation, Ok(Items::Directory(found))));
}

/// Folders mode on a server with the roots `a` and `b`, everything read.
fn two_roots() -> State {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    let fx = reply_roots(&mut state, &fx, &["a", "b"]);
    reply_contents(&mut state, &fx, &["x", "y"], &[1, 2]);
    state
}

#[test]
fn several_roots_are_switches_over_their_contents() {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    let fx = reply_roots(&mut state, &fx, &["a", "b"]);
    assert_eq!(fetches(&fx)[0].1, merged_of(&["a", "b"], &[]));
    assert_eq!(rows(&state), ["[x] a", "[x] b", "(Cargando…)"]);
    reply_contents(&mut state, &fx, &["x"], &[1]);
    assert_eq!(rows(&state), ["[x] a", "[x] b", "x/", "Song 1"]);
    assert_eq!(at(&state), 2);
}

#[test]
fn a_switch_toggled_from_the_list_keeps_the_cursor() {
    let mut state = two_roots();
    act(&mut state, Action::Top);
    act(&mut state, Action::Down);

    let fx = act(&mut state, Action::Enter);
    assert!(state.hidden_folders.contains("b"));
    assert_eq!(state.settings_panel, None);
    assert_eq!(state.settings([None, None]).hidden_folders.len(), 1);
    assert_eq!(rows(&state), ["[x] a", "[ ] b", "(Cargando…)"]);
    assert_eq!(at(&state), 1);
    let fx = reply_roots(&mut state, &fx, &["a", "b"]);
    assert_eq!(fetches(&fx)[0].1, merged_of(&["a"], &["b"]));
    reply_contents(&mut state, &fx, &["x"], &[]);
    assert_eq!(rows(&state), ["[x] a", "[ ] b", "x/"]);
    assert_eq!(at(&state), 1);

    // The mouse toggles the row it is on, wherever the cursor was.
    state.focus = Focus::Sidebar;
    let fx = act(&mut state, Action::ToggleRoot(0));
    assert_eq!((state.focus, at(&state)), (Focus::List, 0));
    assert!(state.hidden_folders.contains("a"));
    // With no root left nothing is asked for: it would bring everything.
    assert!(fetches(&reply_roots(&mut state, &fx, &["a", "b"])).is_empty());
    assert_eq!(rows(&state), ["[ ] a", "[ ] b"]);
    assert_eq!(at(&state), 0);
    assert!(fetches(&act(&mut state, Action::ToggleRoot(5))).is_empty());
}

#[test]
fn a_late_answer_does_not_replace_a_newer_selection() {
    let mut state = two_roots();
    act(&mut state, Action::Top);
    let fx = act(&mut state, Action::Enter);
    let old = reply_roots(&mut state, &fx, &["a", "b"]);
    let fx = act(&mut state, Action::Enter);
    reply_contents(&mut state, &old, &["stale"], &[]);
    assert_eq!(rows(&state), ["[x] a", "[x] b", "(Cargando…)"]);
    let fx = reply_roots(&mut state, &fx, &["a", "b"]);
    reply_contents(&mut state, &fx, &["new"], &[]);
    assert_eq!(rows(&state), ["[x] a", "[x] b", "new/"]);
    assert_eq!(at(&state), 0);
}

#[test]
fn the_loading_note_is_not_a_place_for_the_cursor() {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    let fx = reply_roots(&mut state, &fx, &["a", "b"]);
    assert!(state.subject().is_none());
    act(&mut state, Action::Down);
    act(&mut state, Action::Bottom);
    assert_eq!(at(&state), 2);
    act(&mut state, Action::Up);
    act(&mut state, Action::Down);
    assert_eq!(at(&state), 1);
    // Having moved to a switch, the cursor stays there.
    reply_contents(&mut state, &fx, &["x"], &[]);
    assert_eq!(at(&state), 1);
}

#[test]
fn a_switch_takes_no_queueing_marks_or_menu() {
    let mut state = two_roots();
    act(&mut state, Action::Top);
    assert!(state.subject().is_none());
    assert!(!state.usable(Action::Append) && !state.usable(Action::ContextMenu));
    for action in [
        Action::Append,
        Action::PlayNext,
        Action::ContextMenu,
        Action::ToggleFavorite,
        Action::Rate,
        Action::SetRating(3),
        Action::AddToPlaylist,
    ] {
        assert!(act(&mut state, action).is_empty(), "{action:?}");
    }
    assert!(state.menu.is_none() && state.dialog.is_none());
    assert!(state.queue.entries.is_empty());
}

#[test]
fn the_contents_under_the_switches_are_played_and_marked() {
    let mut state = two_roots();
    assert_eq!(rows(&state)[2..], ["x/", "y/", "Song 1", "Song 2"]);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(fetches(&fx)[0].1, Request::Directory(FolderId("x".into())));
    act(&mut state, Action::Back);

    act(&mut state, Action::ToggleFavorite);
    let marked = state.subject().unwrap().mark();
    assert!(marked.starred);

    act(&mut state, Action::Bottom);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(plays(&fx).len(), 1);
    assert_eq!(state.queue.current, Some(1));
    assert_eq!(state.queue.entries.len(), 2);
}

#[test]
fn contents_that_cannot_be_read_leave_the_switches() {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    let fx = reply_roots(&mut state, &fx, &["a", "b"]);
    let (generation, _) = fetches(&fx)[0];
    send(&mut state, Msg::Loaded(generation, Err("sin red".into())));
    assert_eq!(rows(&state), ["[x] a", "[x] b", "!sin red"]);
    assert_eq!(at(&state), 2);

    let fx = act(&mut state, Action::Enter);
    assert_eq!(fetches(&fx)[0].1, merged_of(&["a", "b"], &[]));
    assert_eq!(rows(&state)[2], "(Cargando…)");
    let (generation, _) = fetches(&fx)[0];
    send(&mut state, Msg::Loaded(generation, Err("sin red".into())));

    // Choosing the section again retries too, from the roots.
    let fx = act(&mut state, Action::Go(Section::Artists));
    assert_eq!(fetches(&fx)[0].1, Request::MusicFolders);
}

#[test]
fn a_lone_hidden_root_can_be_shown_again() {
    let mut state = State::default();
    state.hidden_folders.insert("a".into());
    let fx = act(&mut state, Action::ToggleBrowse);
    assert!(fetches(&reply_roots(&mut state, &fx, &["a"])).is_empty());
    assert_eq!(rows(&state), ["[ ] a"]);
    let fx = act(&mut state, Action::Enter);
    let fx = reply_roots(&mut state, &fx, &["a"]);
    let index = Request::FolderIndex(MusicFolderId("a".into()));
    assert_eq!(fetches(&fx)[0].1, index);
    answer_all(&mut state, &fx);
    assert_eq!(rows(&state), ["Dir 1/"]);
    assert_eq!(at(&state), 0);
}

#[test]
fn a_server_with_no_roots_lists_nothing() {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    assert!(fetches(&reply_roots(&mut state, &fx, &[])).is_empty());
    assert!(rows(&state).is_empty());
}

#[test]
fn the_theme_setting_goes_round_the_themes_there_are() {
    let row = crate::Setting::ALL
        .iter()
        .position(|s| *s == crate::Setting::Theme)
        .unwrap();
    let mut state = State::default();
    act(&mut state, Action::OpenSettings);
    // With no themes there is nothing to choose.
    act(&mut state, Action::SettingsActivate(row));
    assert_eq!((state.theme.clone(), state.theme_name()), (None, ""));

    state.themes = ["mocha", "latte", "mía"].map(String::from).to_vec();
    assert_eq!(state.theme_name(), "mocha");
    for next in ["latte", "mía", "mocha"] {
        act(&mut state, Action::SettingsActivate(row));
        assert_eq!(state.theme.as_deref(), Some(next));
        assert_eq!(state.settings([None, None]).theme, state.theme);
    }
    // A name there is no theme for is kept, and counts as the default.
    state.theme = Some("perdido".into());
    assert_eq!(state.theme_name(), "mocha");
    act(&mut state, Action::Enter);
    assert_eq!(state.theme.as_deref(), Some("latte"));
}

/// The panel row of the root at `i`.
fn root_row(i: usize) -> usize {
    crate::Setting::ALL.len() + i
}

#[test]
fn hidden_roots_are_left_out_but_still_listed_in_the_panel() {
    let mut state = State::default();
    state.hidden_folders.extend(["b".into(), "gone".into()]);
    let fx = act(&mut state, Action::ToggleBrowse);
    let fx = reply_roots(&mut state, &fx, &["a", "b", "c"]);
    assert_eq!(fetches(&fx)[0].1, merged_of(&["a", "c"], &["b"]));
    assert_eq!(rows(&state)[..3], ["[x] a", "[ ] b", "[x] c"]);
    assert_eq!(state.music_folders.len(), 3);
    assert_eq!(state.settings_rows(), root_row(3));
}

#[test]
fn switching_a_root_reloads_the_folders() {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    reply_roots(&mut state, &fx, &["a", "b", "c"]);
    assert!(fetches(&act(&mut state, Action::OpenSettings)).is_empty());

    let fx = act(&mut state, Action::SettingsActivate(root_row(1)));
    assert!(state.hidden_folders.contains("b"));
    assert_eq!(state.settings_panel, Some(root_row(1)));
    reply_roots(&mut state, &fx, &["a", "b", "c"]);
    assert_eq!(rows(&state)[..3], ["[x] a", "[ ] b", "[x] c"]);

    let fx = act(&mut state, Action::Enter);
    assert!(state.hidden_folders.is_empty());
    reply_roots(&mut state, &fx, &["a", "b", "c"]);
    assert_eq!(rows(&state)[..3], ["[x] a", "[x] b", "[x] c"]);

    act(&mut state, Action::Bottom);
    assert_eq!(state.settings_panel, Some(root_row(2)));
    assert!(fetches(&act(&mut state, Action::SettingsActivate(root_row(9)))).is_empty());
    assert_eq!(state.settings_panel, Some(root_row(2)));
}

#[test]
fn the_panel_and_the_switches_agree() {
    let mut state = two_roots();
    act(&mut state, Action::OpenSettings);
    let fx = act(&mut state, Action::SettingsActivate(root_row(0)));
    assert_eq!(rows(&state), ["[ ] a", "[x] b", "(Cargando…)"]);
    let fx = reply_roots(&mut state, &fx, &["a", "b"]);
    reply_contents(&mut state, &fx, &["y"], &[]);
    assert_eq!(rows(&state), ["[ ] a", "[x] b", "y/"]);
    assert_eq!(at(&state), 2);
    let fx = act(&mut state, Action::SettingsActivate(root_row(1)));
    assert!(fetches(&reply_roots(&mut state, &fx, &["a", "b"])).is_empty());
    assert_eq!(rows(&state), ["[ ] a", "[ ] b"]);
    assert_eq!(at(&state), 0);
}

#[test]
fn switching_a_root_drops_the_search_made_over_the_folders() {
    let mut state = in_folders();
    let fx = search_for(&mut state, "song");
    answer_all(&mut state, &fx);
    act(&mut state, Action::SearchBlur);
    act(&mut state, Action::OpenSettings);
    let fx = act(&mut state, Action::SettingsActivate(root_row(0)));
    assert!(state.query.is_empty());
    assert_eq!(state.stacks[0].len(), 1);
    assert_eq!(fetches(&fx)[0].1, Request::MusicFolders);
}

#[test]
fn the_panel_asks_for_the_roots_once_and_survives_a_failure() {
    let mut state = library();
    let fx = act(&mut state, Action::OpenSettings);
    let (generation, _) = fetches(&fx)[0];
    act(&mut state, Action::CloseSettings);
    assert!(fetches(&act(&mut state, Action::OpenSettings)).is_empty());

    send(&mut state, Msg::Loaded(generation, Err("sin red".into())));
    assert_eq!(state.folders_fetch, None);
    assert!(state.music_folders.is_empty());

    act(&mut state, Action::CloseSettings);
    let fx = act(&mut state, Action::OpenSettings);
    reply_roots(&mut state, &fx, &["a"]);
    // By tags the artists on screen are asked for again.
    let fx = act(&mut state, Action::SettingsActivate(root_row(0)));
    assert_eq!(fetches(&fx)[0].1, Request::Artists);
    assert!(state.hidden_folders.contains("a"));
}

/// Opens the panel of a library with two roots and switches the first one.
fn switch_first_root(state: &mut State) -> Vec<Effect> {
    let fx = act(state, Action::OpenSettings);
    if !fetches(&fx).is_empty() {
        reply_roots(state, &fx, &["a", "b"]);
    }
    let fx = act(state, Action::SettingsActivate(root_row(0)));
    act(state, Action::CloseSettings);
    fx
}

#[test]
fn switching_a_root_starts_the_library_sections_again() {
    let mut state = library();
    for section in [Section::Albums, Section::Random, Section::Playlists] {
        let fx = act(&mut state, Action::Go(section));
        answer_all(&mut state, &fx);
    }

    // Playlists stay; the rest is asked for again on the next visit.
    assert!(fetches(&switch_first_root(&mut state)).is_empty());
    assert_eq!(state.stacks[Section::Playlists.index()].len(), 1);
    for section in [Section::Artists, Section::Albums, Section::Random] {
        assert!(state.stacks[section.index()].is_empty());
    }
    let fx = act(&mut state, Action::Go(Section::Albums));
    assert_eq!(fetches(&fx)[0].1, Request::Albums { offset: 0 });
    answer_all(&mut state, &fx);

    // The one on screen is asked for at once.
    let fx = switch_first_root(&mut state);
    assert_eq!(fetches(&fx)[0].1, Request::Albums { offset: 0 });
}

#[test]
fn switching_a_root_drops_a_search_made_from_the_queue() {
    let mut state = library();
    act(&mut state, Action::Go(Section::Queue));
    let fx = search_for(&mut state, "song");
    answer_all(&mut state, &fx);
    act(&mut state, Action::SearchBlur);

    switch_first_root(&mut state);
    assert!(state.query.is_empty());
    assert_eq!(state.section, Section::Queue);
    assert!(state.stacks[Section::Artists.index()].is_empty());
}

#[test]
fn a_folder_is_queued_with_everything_under_it() {
    let mut state = in_folders();
    let fx = act(&mut state, Action::Append);
    let under = Request::FolderSongs(FolderId("d1".into()));
    assert_eq!(fetches(&fx)[0].1, under);
    answer_all(&mut state, &fx);
    assert_eq!(state.queue.entries.len(), 2);
}

#[test]
fn a_theme_or_a_scene_can_be_chosen_by_position() {
    let mut state = State {
        themes: vec!["mocha".into(), "latte".into()],
        scenes: vec!["bosque".into(), "mar".into()],
        ..State::default()
    };
    assert!(update(&mut state, Msg::Action(Action::SetTheme(1))).is_empty());
    update(&mut state, Msg::Action(Action::SetTheme(9)));
    assert_eq!(state.theme_name(), "latte");

    update(&mut state, Msg::Action(Action::Gallery));
    let effects = update(&mut state, Msg::Action(Action::SetScene(1)));
    assert!(matches!(effects.as_slice(), [Effect::SelectArt(1, 2)]));
    assert!(state.gallery.is_none());
    assert!(update(&mut state, Msg::Action(Action::SetScene(2))).is_empty());
}

// ---------------------------------------------------------------- remote search

/// Runs a search as an outside caller does, returning the generation asked.
fn remote_search(state: &mut State, text: &str) -> u64 {
    act(state, Action::Search);
    for c in text.chars() {
        act(state, Action::SearchChar(c));
    }
    let fx = act(state, Action::SearchSubmit);
    act(state, Action::KeepSearch);
    let generation = fetches(&fx)[0].0;
    assert_eq!(state.remote_search.as_ref().unwrap().generation, generation);
    generation
}

fn kept_songs(state: &State) -> Option<usize> {
    match &state.remote_search.as_ref()?.results {
        Load::Ready(found) => Some(found.songs.len()),
        _ => None,
    }
}

/// A library with an answered remote search.
fn found() -> State {
    let mut state = library();
    let generation = remote_search(&mut state, "so");
    let results = answer(&Request::Search("so".into()));
    send(&mut state, Msg::Loaded(generation, Ok(results)));
    state
}

#[test]
fn a_remote_search_is_kept_while_the_user_moves_on() {
    let mut state = library();
    let generation = remote_search(&mut state, "so");
    act(&mut state, Action::Go(Section::Random));
    let results = answer(&Request::Search("so".into()));
    send(&mut state, Msg::Loaded(generation, Ok(results)));
    assert_eq!(kept_songs(&state), Some(2));
    // A search of the user's does not take its place.
    search_for(&mut state, "other");
    assert_eq!(kept_songs(&state), Some(2));
}

#[test]
fn a_remote_search_keeps_its_failure_and_nothing_without_a_search() {
    let mut state = library();
    for reply in [Err("down".into()), Ok(Items::Songs(Vec::new()))] {
        let failed = reply.is_err();
        let generation = remote_search(&mut state, "so");
        send(&mut state, Msg::Loaded(generation, reply));
        let results = &state.remote_search.as_ref().unwrap().results;
        assert_eq!(matches!(results, Load::Failed(e) if e == "down"), failed);
        assert_eq!(kept_songs(&state), (!failed).then_some(0));
    }
    act(&mut state, Action::SearchCancel);
    act(&mut state, Action::KeepSearch);
    assert!(state.remote_search.is_none());
}

#[test]
fn a_found_song_queues_them_all_and_starts_there() {
    let mut state = found();
    let fx = act(&mut state, Action::PlayFound(1));
    assert_eq!(state.queue.entries.len(), 2);
    assert_eq!(state.queue_cursor, 1);
    assert_eq!(plays(&fx), [token_at(&state, 1)]);
    assert!(plays(&act(&mut state, Action::PlayFound(9))).is_empty());
    state.remote_search = None;
    assert!(act(&mut state, Action::PlayFound(0)).is_empty());
    assert!(act(&mut state, Action::PlayAlbum(0)).is_empty());
}

#[test]
fn a_found_album_is_fetched_then_replaces_the_queue() {
    let mut state = found();
    assert!(act(&mut state, Action::PlayAlbum(9)).is_empty());
    let fx = act(&mut state, Action::PlayAlbum(0));
    let (generation, request) = fetches(&fx)[0].clone();
    assert_eq!(request, Request::AlbumSongs(AlbumId("al1".into())));
    let fx = send(&mut state, Msg::Loaded(generation, Ok(answer(&request))));
    assert!(matches!(state.album_play, Some((_, Load::Ready(())))));
    assert_eq!(state.queue.entries.len(), 3);
    assert_eq!(plays(&fx), [token_at(&state, 0)]);
}

#[test]
fn an_album_without_songs_or_unreadable_leaves_the_queue_alone() {
    for reply in [Ok(Items::Songs(Vec::new())), Err("down".into())] {
        let mut state = found();
        let fx = act(&mut state, Action::PlayAlbum(0));
        send(&mut state, Msg::Loaded(fetches(&fx)[0].0, reply));
        assert!(matches!(state.album_play, Some((_, Load::Failed(_)))));
        assert!(state.queue.entries.is_empty());
    }
}

#[test]
fn a_found_song_chosen_later_beats_an_album_still_on_its_way() {
    let mut state = found();
    let fx = act(&mut state, Action::PlayAlbum(0));
    act(&mut state, Action::PlayFound(0));
    let (generation, request) = fetches(&fx)[0].clone();
    let fx = send(&mut state, Msg::Loaded(generation, Ok(answer(&request))));
    assert!(plays(&fx).is_empty());
    assert_eq!(state.queue.entries.len(), 2);
}

#[test]
fn hiding_a_folder_forgets_what_was_found() {
    let mut state = found();
    act(&mut state, Action::PlayAlbum(0));
    state.music_folders = vec![MusicFolder {
        id: MusicFolderId("m1".into()),
        name: "Music".into(),
    }];
    act(&mut state, Action::OpenSettings);
    act(
        &mut state,
        Action::SettingsActivate(crate::Setting::ALL.len()),
    );
    assert!(state.remote_search.is_none() && state.album_play.is_none());
}

#[test]
fn a_playback_failure_is_recorded() {
    let mut state = playing();
    let token = token_at(&state, 0);
    let why = tuisonic_domain::Reason::TimedOut;
    send(&mut state, Msg::Player(PlayerEvent::Failed(token, why)));
    let failure = &state.play_failure;
    assert_eq!((failure.count, failure.token), (1, token));
    assert_eq!(failure.reason, "se agotó el tiempo de espera");
}

/// Folders mode, inside a folder that holds these subfolders and songs.
fn inside(folders: &[&str], songs: &[u32]) -> State {
    let mut state = in_folders();
    let fx = act(&mut state, Action::Enter);
    reply_contents(&mut state, &fx, folders, songs);
    state
}

#[test]
fn folders_of_one_artist_become_one_selectable_row() {
    let mut state = inside(
        &["Armin Van Buuren, Joa", "Armin Van Buuren", "Zebra"],
        &[1],
    );
    assert_eq!(rows(&state), ["Armin Van Buuren/", "Zebra/", "Song 1"]);
    // The group row is where the cursor starts, and it can be moved onto.
    assert_eq!(at(&state), 0);
    act(&mut state, Action::Down);
    assert_eq!(at(&state), 1);
}

#[test]
fn arrows_move_one_row_per_group_and_per_folder() {
    let mut state = inside(&["Alpha & B", "Alpha & C", "Beta, C", "Beta & D"], &[]);
    assert_eq!(rows(&state), ["Alpha/", "Beta/"]);
    act(&mut state, Action::Down);
    assert_eq!(at(&state), 1);
    // Down from the last row stays there, and Up comes back.
    act(&mut state, Action::Down);
    assert_eq!(at(&state), 1);
    act(&mut state, Action::Up);
    assert_eq!(at(&state), 0);
}

#[test]
fn enter_on_a_group_opens_its_folders_in_name_order() {
    let mut state = inside(&["Alpha & C", "alpha & b", "Zebra"], &[]);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(
        fetches(&fx)[0].1,
        Request::Group(vec![
            named("alpha & b", "alpha & b"),
            named("Alpha & C", "Alpha & C")
        ])
    );
    answer_all(&mut state, &fx);
    let page = state.page().unwrap();
    assert_eq!(page.title, "alpha");
    // Only the member folders: no songs, and no group row in the way.
    assert_eq!(rows(&state), ["alpha & b/", "Alpha & C/"]);
    assert_eq!(at(&state), 0);
}

#[test]
fn enter_on_a_member_of_a_group_opens_that_folder() {
    let mut state = inside(&["Alpha & C", "alpha & b", "Zebra"], &[]);
    let fx = act(&mut state, Action::Enter);
    answer_all(&mut state, &fx);
    act(&mut state, Action::Down);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(
        fetches(&fx)[0].1,
        Request::Directory(FolderId("Alpha & C".into()))
    );
}

#[test]
fn back_from_a_group_returns_to_the_listing_with_the_cursor_on_the_group() {
    let mut state = inside(&["Alpha", "Beta & X", "beta, y"], &[]);
    act(&mut state, Action::Down);
    assert_eq!(at(&state), 1);
    let fx = act(&mut state, Action::Enter);
    answer_all(&mut state, &fx);
    assert_eq!(rows(&state), ["Beta & X/", "beta, y/"]);
    act(&mut state, Action::Back);
    assert_eq!(rows(&state), ["Alpha/", "Beta/"]);
    assert_eq!(at(&state), 1);
}

#[test]
fn singletons_and_groups_count_rows_and_songs_correctly() {
    let mut state = inside(
        &[
            "Alpha & B",
            "Alpha & C",
            "Beta",
            "Beta & D",
            "Beta, E",
            "Gamma",
        ],
        &[1],
    );
    // The three Beta folders share one row, so there are four rows, not six.
    assert_eq!(rows(&state), ["Alpha/", "Beta/", "Gamma/", "Song 1"]);
    // Going through all of them at once finds the same ones.
    let Some(Load::Ready(items)) = state.page().map(|p| &p.content) else {
        panic!("the page is there");
    };
    let one_by_one = (0..items.len()).filter_map(|i| items.row(i));
    let all: Vec<String> = items.rows().map(|r| format!("{r:?}")).collect();
    assert_eq!(
        all,
        one_by_one.map(|r| format!("{r:?}")).collect::<Vec<_>>()
    );
    act(&mut state, Action::Bottom);
    assert_eq!(at(&state), 3);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(plays(&fx).len(), 1);
    assert_eq!(state.queue.entries.len(), 1);
    // The group row holds all three, and the page of it lists them.
    act(&mut state, Action::Up);
    act(&mut state, Action::Up);
    let fx = act(&mut state, Action::Enter);
    answer_all(&mut state, &fx);
    assert_eq!(rows(&state), ["Beta/", "Beta & D/", "Beta, E/"]);
}

#[test]
fn enter_on_a_singleton_still_opens_that_folder() {
    let mut state = inside(&["Alpha", "Beta", "Gamma"], &[]);
    act(&mut state, Action::Down);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(
        fetches(&fx)[0].1,
        Request::Directory(FolderId("Beta".into()))
    );
}

#[test]
fn songs_play_from_their_place_after_the_folder_rows() {
    let mut state = inside(&["Alpha & B", "Alpha & C", "Gamma"], &[1, 2]);
    // A group row, one folder, then two songs.
    assert_eq!(rows(&state), ["Alpha/", "Gamma/", "Song 1", "Song 2"]);
    act(&mut state, Action::Bottom);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(plays(&fx).len(), 1);
    assert_eq!(state.queue.entries.len(), 2);
    assert_eq!(state.queue.current, Some(1));
}

#[test]
fn songs_of_a_top_level_with_groups_start_after_all_folder_rows() {
    let mut state = State::default();
    let fx = act(&mut state, Action::ToggleBrowse);
    let fx = reply_roots(&mut state, &fx, &["a", "b"]);
    reply_contents(&mut state, &fx, &["Alpha & B", "Alpha & C"], &[7]);
    assert_eq!(rows(&state), ["[x] a", "[x] b", "Alpha/", "Song 7"]);
    act(&mut state, Action::Bottom);
    let fx = act(&mut state, Action::Enter);
    assert_eq!(plays(&fx).len(), 1);
    assert_eq!(state.queue.entries.len(), 1);
    assert_eq!(state.queue.current, Some(0));
}
