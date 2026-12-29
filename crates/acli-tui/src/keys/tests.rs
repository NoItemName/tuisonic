use std::collections::HashSet;

use super::*;

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn every_key_of_the_table_reaches_its_action() {
    for binding in BINDINGS {
        for &code in binding.keys {
            assert_eq!(action(press(code), false, false), Some(binding.action));
        }
        for lang in [Lang::Es, Lang::En] {
            assert!(!binding.label(lang).is_empty() && !binding.help.get(lang).is_empty());
        }
    }
}

#[test]
fn key_names_follow_the_language() {
    let space = BINDINGS.iter().find(|b| b.action == Action::PlayPause);
    let names = space.map(|b| (b.label(Lang::Es), b.label(Lang::En)));
    assert_eq!(names, Some(("Espacio", "Space")));
}

#[test]
fn no_key_is_bound_twice() {
    let mut seen = HashSet::new();
    for code in BINDINGS.iter().flat_map(|b| b.keys) {
        assert!(seen.insert(*code), "{code:?} twice");
    }
}

#[test]
fn the_table_can_be_built_at_run_time_too() {
    let binding = bind(&[C('y')], "y", Action::Quit, Text::Quit);
    assert_eq!(
        (binding.label(Lang::Es), binding.action),
        ("y", Action::Quit)
    );
    let binding = named(&[C('y')], Text::KeySpace, Action::Quit, Text::Quit);
    assert_eq!(binding.label(Lang::En), "Space");
    assert_eq!(binding.keys, [C('y')]);
}

/// Listing every variant makes a new action fail to compile here until
/// somebody says how it is reached.
fn from_the_keyboard(a: Action) -> bool {
    match a {
        // Reached through the table.
        Action::Up
        | Action::Down
        | Action::Top
        | Action::Bottom
        | Action::PageUp
        | Action::PageDown
        | Action::Back
        | Action::Crumb(_)
        | Action::Enter
        | Action::FocusNext
        | Action::FocusPrev
        | Action::Go(_)
        | Action::PlayPause
        | Action::Next
        | Action::Previous
        | Action::SeekBack
        | Action::SeekForward
        | Action::VolumeDown
        | Action::VolumeUp
        | Action::Shuffle
        | Action::Repeat
        | Action::Append
        | Action::PlayNext
        | Action::Remove
        | Action::Search
        | Action::ToggleSidebar
        | Action::ToggleStage
        | Action::Ambient
        | Action::Gallery
        | Action::ShuffleArt
        | Action::CycleViz
        | Action::CycleMotion
        | Action::FullScreen
        | Action::Lyrics
        | Action::ToggleCover
        | Action::ToggleBrowse
        | Action::Help
        | Action::OpenSettings
        | Action::ScanLibrary
        | Action::Quit => true,
        // While typing.
        Action::SearchChar(_)
        | Action::SearchBackspace
        | Action::SearchSubmit
        | Action::SearchCancel => false,
        // Mouse or remote forms of something a key already does.
        Action::SearchBlur
        | Action::GalleryTab(_)
        | Action::CloseSettings
        | Action::SettingsMove(_)
        | Action::SettingsActivate(_)
        | Action::Focus(_)
        | Action::Select(..)
        | Action::Scroll(..)
        | Action::SeekRatio(_)
        | Action::Play
        | Action::Pause
        | Action::Stop
        | Action::SeekBy(_)
        | Action::SeekTo(_)
        | Action::SetVolume(_)
        | Action::SetTheme(_)
        | Action::SetScene(_)
        // Only from outside.
        | Action::KeepSearch
        | Action::PlayFound(_)
        | Action::PlayAlbum(_) => false,
    }
}

#[test]
fn every_keyboard_action_has_a_key() {
    let bound: Vec<Action> = BINDINGS.iter().map(|b| b.action).collect();
    assert!(bound.iter().all(|a| from_the_keyboard(*a)));
    // 39 plain actions, with five sections for Go.
    assert_eq!(bound.len(), 43);
    for section in Section::ALL {
        assert!(bound.contains(&Action::Go(section)));
    }
    let distinct: HashSet<String> = bound.iter().map(|a| format!("{a:?}")).collect();
    assert_eq!(distinct.len(), bound.len());
}

#[test]
fn typing_only_edits_the_text() {
    for binding in BINDINGS {
        for &code in binding.keys {
            let got = action(press(code), true, false);
            let expected = match code {
                C(c) => Some(Action::SearchChar(c)),
                KeyCode::Enter | KeyCode::Down => Some(Action::SearchSubmit),
                KeyCode::Esc => Some(Action::SearchCancel),
                // Outside the search box it goes back.
                KeyCode::Backspace => Some(Action::SearchBackspace),
                _ => None,
            };
            assert_eq!(got, expected, "{code:?}");
        }
    }
}

#[test]
fn the_help_only_closes() {
    for code in [KeyCode::Esc, C('?'), C('q')] {
        assert_eq!(action(press(code), false, true), Some(Action::Help));
    }
    for code in [C('n'), C(' '), KeyCode::Enter, C('t')] {
        assert_eq!(action(press(code), false, true), None);
    }
}

#[test]
fn modifiers() {
    let with = |c, m, typing, help| action(KeyEvent::new(C(c), m), typing, help);
    let ctrl = KeyModifiers::CONTROL;
    for (typing, help) in [(false, false), (true, false), (false, true)] {
        assert_eq!(with('c', ctrl, typing, help), Some(Action::Quit));
    }
    assert_eq!(with('b', ctrl, false, false), Some(Action::ToggleSidebar));
    assert_eq!(with('b', ctrl, true, false), None);
    assert_eq!(with('b', ctrl, false, true), None);
    assert_eq!(with('n', ctrl, false, false), None);
    assert_eq!(with('n', KeyModifiers::ALT, false, false), None);
    assert_eq!(
        with('G', KeyModifiers::SHIFT, false, false),
        Some(Action::Bottom)
    );
}
