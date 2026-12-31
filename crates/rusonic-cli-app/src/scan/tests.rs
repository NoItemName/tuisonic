use std::time::Duration;

use rusonic_cli_domain::{Browse, Lang, MusicFolder, MusicFolderId, ScanStatus};

use super::{Scan, Vacancy};
use crate::{Action, Effect, Items, Msg, Request, Section, State, update};

fn act(state: &mut State, action: Action) -> Vec<Effect> {
    update(state, Msg::Action(action))
}

fn tick(state: &mut State, ms: u64) -> Vec<Effect> {
    update(state, Msg::Tick(Duration::from_millis(ms)))
}

fn fetches(fx: &[Effect]) -> Vec<(u64, Request)> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Fetch(g, r) => Some((*g, r.clone())),
            _ => None,
        })
        .collect()
}

/// The only request in `fx`.
fn only(fx: &[Effect]) -> (u64, Request) {
    let found = fetches(fx);
    assert_eq!(found.len(), 1, "{found:?}");
    found[0].clone()
}

fn reply(state: &mut State, fx: &[Effect], items: Items) -> Vec<Effect> {
    let (generation, _) = only(fx);
    update(state, Msg::Loaded(generation, Ok(items)))
}

fn fail(state: &mut State, fx: &[Effect]) -> Vec<Effect> {
    let (generation, _) = only(fx);
    update(state, Msg::Loaded(generation, Err("boom".into())))
}

fn status(scanning: bool, count: u64) -> Items {
    Items::Scan(ScanStatus { scanning, count })
}

/// A library whose artists came back empty.
fn empty() -> State {
    let mut state = State {
        lang: Lang::En,
        ..State::default()
    };
    let fx = update(&mut state, Msg::Init);
    reply(&mut state, &fx, Items::Artists(Vec::new()));
    state
}

/// The same, with the scan confirmed; also the request to start it.
fn confirmed() -> (State, Vec<Effect>) {
    let mut state = empty();
    assert!(act(&mut state, Action::ScanLibrary).is_empty());
    let fx = act(&mut state, Action::Enter);
    assert_eq!(only(&fx).1, Request::StartScan);
    (state, fx)
}

fn count(state: &State) -> u64 {
    match state.scan {
        Some(Scan::Running(progress)) => progress.count,
        other => panic!("not running: {other:?}"),
    }
}

fn toast(state: &State) -> &str {
    state.toasts.last().map_or("", |t| t.text.as_str())
}

#[test]
fn nothing_is_scanned_without_a_confirmation() {
    let mut state = empty();
    assert_eq!(state.vacancy(), Some(Vacancy::Library));
    assert!(tick(&mut state, 60_000).is_empty());
    assert!(act(&mut state, Action::ScanLibrary).is_empty());
    assert_eq!(state.scan, Some(Scan::Asking));
    assert!(tick(&mut state, 60_000).is_empty());
    // Asking again, or moving about, does not answer it.
    for action in [Action::ScanLibrary, Action::Down, Action::FocusNext] {
        assert!(act(&mut state, action).is_empty());
        assert_eq!(state.scan, Some(Scan::Asking));
    }
    // Playback still works under the question.
    act(&mut state, Action::VolumeDown);
    assert_eq!(state.scan, Some(Scan::Asking));
    assert!(act(&mut state, Action::Back).is_empty());
    assert_eq!(state.scan, None);
}

#[test]
fn going_elsewhere_drops_the_question() {
    let mut state = empty();
    act(&mut state, Action::ScanLibrary);
    let fx = act(&mut state, Action::Go(Section::Albums));
    assert_eq!(only(&fx).1, Request::Albums { offset: 0 });
    assert_eq!(state.scan, None);
}

#[test]
fn a_running_scan_is_followed_and_the_library_read_again() {
    let (mut state, fx) = confirmed();
    assert!(reply(&mut state, &fx, status(true, 5)).is_empty());
    assert_eq!(count(&state), 5);
    assert!(tick(&mut state, 500).is_empty());
    let fx = tick(&mut state, 500);
    assert_eq!(only(&fx).1, Request::ScanStatus);
    // One look at a time, and no second scan.
    assert!(tick(&mut state, 5_000).is_empty());
    assert!(act(&mut state, Action::ScanLibrary).is_empty());
    let fx = reply(&mut state, &fx, status(false, 12));
    assert_eq!(only(&fx).1, Request::Artists);
    assert_eq!(state.scan, None);
    assert_eq!(toast(&state), "Scan finished: 12 items");
}

#[test]
fn a_scan_that_has_not_begun_is_waited_for() {
    let (mut state, fx) = confirmed();
    reply(&mut state, &fx, status(false, 0));
    for _ in 0..2 {
        let fx = tick(&mut state, 1_000);
        assert!(reply(&mut state, &fx, status(false, 0)).is_empty());
    }
    let fx = tick(&mut state, 1_000);
    let fx = reply(&mut state, &fx, status(false, 0));
    assert_eq!(only(&fx).1, Request::Artists);
    assert_eq!(state.scan, None);
}

#[test]
fn a_scan_that_cannot_start_says_why() {
    let (mut state, fx) = confirmed();
    assert!(fail(&mut state, &fx).is_empty());
    assert_eq!(state.scan, None);
    assert_eq!(toast(&state), "Could not scan: boom");
}

#[test]
fn a_few_failed_looks_are_tolerated() {
    let (mut state, fx) = confirmed();
    reply(&mut state, &fx, status(true, 1));
    for _ in 0..2 {
        let fx = tick(&mut state, 1_000);
        fail(&mut state, &fx);
    }
    // An answer forgets the failures before it.
    let fx = tick(&mut state, 1_000);
    reply(&mut state, &fx, status(true, 2));
    for _ in 0..2 {
        let fx = tick(&mut state, 1_000);
        fail(&mut state, &fx);
    }
    assert_eq!(count(&state), 2);
    let fx = tick(&mut state, 1_000);
    fail(&mut state, &fx);
    assert_eq!(state.scan, None);
}

#[test]
fn an_answer_of_another_kind_keeps_the_scan_going() {
    let (mut state, fx) = confirmed();
    reply(&mut state, &fx, Items::Songs(Vec::new()));
    assert_eq!(count(&state), 0);
}

#[test]
fn only_the_top_of_an_empty_library_offers_a_scan() {
    let mut state = State::default();
    let fx = update(&mut state, Msg::Init);
    // Still loading.
    assert_eq!(state.vacancy(), None);
    act(&mut state, Action::ScanLibrary);
    assert_eq!(state.scan, None);
    let artist = rusonic_cli_domain::Artist {
        id: rusonic_cli_domain::ArtistId("a".into()),
        name: "A".into(),
        album_count: None,
        mark: Default::default(),
    };
    reply(&mut state, &fx, Items::Artists(vec![artist]));
    assert_eq!(state.vacancy(), None);
    // An artist without albums is not an empty library.
    let fx = act(&mut state, Action::Enter);
    reply(&mut state, &fx, Items::Albums(Vec::new()));
    assert_eq!(state.vacancy(), None);
    let fx = act(&mut state, Action::Go(Section::Playlists));
    reply(&mut state, &fx, Items::Playlists(Vec::new()));
    assert_eq!(state.vacancy(), None);
    act(&mut state, Action::Go(Section::Queue));
    assert_eq!(state.vacancy(), None);
    act(&mut state, Action::ScanLibrary);
    assert_eq!(state.scan, None);
}

#[test]
fn panels_give_way_to_the_question_and_ambient_does_not_ask() {
    for open in [Action::Gallery, Action::OpenSettings] {
        let mut state = empty();
        act(&mut state, open);
        act(&mut state, Action::ScanLibrary);
        assert_eq!(state.scan, Some(Scan::Asking));
        assert!(state.gallery.is_none() && state.settings_panel.is_none());
    }
    let mut state = empty();
    act(&mut state, Action::Ambient);
    act(&mut state, Action::ScanLibrary);
    assert_eq!(state.scan, None);
}

fn roots(ids: &[&str]) -> Items {
    let root = |id: &&str| MusicFolder {
        id: MusicFolderId((*id).into()),
        name: (*id).into(),
    };
    Items::MusicFolders(ids.iter().map(root).collect())
}

/// An empty library while `hidden` is hidden; also the request for the roots.
fn empty_hiding(hidden: &str) -> (State, Vec<Effect>) {
    let mut state = State::default();
    state.hidden_folders.insert(hidden.into());
    let fx = update(&mut state, Msg::Init);
    let fx = reply(&mut state, &fx, Items::Artists(Vec::new()));
    assert_eq!(only(&fx).1, Request::MusicFolders);
    assert_eq!(state.vacancy(), Some(Vacancy::Checking));
    (state, fx)
}

#[test]
fn hidden_folders_are_not_an_empty_library() {
    let (mut state, fx) = empty_hiding("m1");
    act(&mut state, Action::ScanLibrary);
    assert_eq!(state.scan, None);
    reply(&mut state, &fx, roots(&["m1", "m2"]));
    assert_eq!(state.vacancy(), Some(Vacancy::Hidden));
    act(&mut state, Action::ScanLibrary);
    assert_eq!(state.scan, None);
}

#[test]
fn a_hidden_folder_that_is_gone_does_not_count() {
    let (mut state, fx) = empty_hiding("old");
    reply(&mut state, &fx, roots(&["m1", "m2"]));
    assert_eq!(state.vacancy(), Some(Vacancy::Library));
}

#[test]
fn the_roots_are_asked_for_only_once() {
    let (mut state, fx) = empty_hiding("m1");
    assert!(fail(&mut state, &fx).is_empty());
    assert!(tick(&mut state, 1_000).is_empty());
    assert_eq!(state.vacancy(), Some(Vacancy::Library));
}

#[test]
fn folder_browsing_knows_its_roots_at_once() {
    let mut state = State {
        browse: Browse::Folders,
        ..State::default()
    };
    state.hidden_folders.insert("m1".into());
    let fx = update(&mut state, Msg::Init);
    assert!(reply(&mut state, &fx, roots(&["m1"])).is_empty());
    // The switch of the hidden root is there to show it again.
    assert_eq!(state.vacancy(), None);
    assert!(state.switch_at(0));
}
