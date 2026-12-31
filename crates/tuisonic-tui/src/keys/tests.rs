use std::collections::HashSet;

use super::*;

fn keymap(table: &[(&str, &[&str])]) -> Result<Keymap, KeymapError> {
    let table = table
        .iter()
        .map(|(action, keys)| {
            let keys = keys.iter().map(|k| (*k).to_owned()).collect();
            ((*action).to_owned(), keys)
        })
        .collect();
    Keymap::new(&table)
}

fn changed(table: &[(&str, &[&str])]) -> Keymap {
    keymap(table).unwrap()
}

/// What a key does outside the search box and the help.
fn does(map: &Keymap, code: KeyCode, mods: KeyModifiers) -> Option<Action> {
    map.action(KeyEvent::new(code, mods), false, false)
}

fn label_of(map: &Keymap, action: Action, lang: Lang) -> String {
    let bound = map.bound().iter().find(|b| b.binding.action == action);
    bound.unwrap().label(lang)
}

const NONE: KeyModifiers = KeyModifiers::NONE;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;
const ALT: KeyModifiers = KeyModifiers::ALT;
const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

#[test]
fn every_key_of_the_table_reaches_its_action() {
    let map = Keymap::default();
    for binding in BINDINGS {
        for chord in binding.chords() {
            assert_eq!(does(&map, chord.code, chord.mods), Some(binding.action));
        }
        for lang in [Lang::Es, Lang::En] {
            assert!(!binding.label(lang).is_empty() && !binding.help.get(lang).is_empty());
        }
    }
}

#[test]
fn key_names_follow_the_language() {
    let map = Keymap::default();
    assert_eq!(label_of(&map, Action::PlayPause, Lang::Es), "Espacio");
    assert_eq!(label_of(&map, Action::PlayPause, Lang::En), "Space");
}

#[test]
fn an_empty_table_keeps_the_default_keys_and_labels() {
    let map = changed(&[]);
    for (bound, binding) in map.bound().iter().zip(BINDINGS) {
        assert_eq!(bound.label(Lang::Es), binding.label(Lang::Es));
        assert_eq!(bound.chords, binding.chords());
    }
}

#[test]
fn no_key_and_no_name_is_used_twice() {
    let mut keys = HashSet::new();
    let mut names = HashSet::new();
    for binding in BINDINGS {
        assert!(names.insert(binding.name), "{} twice", binding.name);
        for chord in binding.chords() {
            assert!(keys.insert((chord.code, chord.mods)), "{chord:?} twice");
        }
    }
}

#[test]
fn the_table_can_be_built_at_run_time_too() {
    let binding = bind("y", &[C('y')], "y", Action::Quit, Text::Quit).ctrl(&['y']);
    assert_eq!(binding.label(Lang::Es), "y");
    assert_eq!(binding.chords().len(), 2);
    let binding = named("y", &[C('y')], Text::KeySpace, Action::Quit, Text::Quit);
    assert_eq!(binding.label(Lang::En), "Space");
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
        | Action::ToggleWords
        | Action::ToggleBrowse
        | Action::Help
        | Action::CommandPalette
        | Action::OpenSettings
        | Action::ScanLibrary
        | Action::Quit
        | Action::ToggleFavorite
        | Action::FavoritePlaying
        | Action::Rate
        | Action::ContextMenu
        | Action::AddToPlaylist
        | Action::AddQueueToPlaylist
        | Action::NewPlaylist
        | Action::RenamePlaylist
        | Action::DeletePlaylist
        | Action::RemoveFromPlaylist
        | Action::MoveUp
        | Action::MoveDown
        // Through the command palette.
        | Action::SetRating(_)
        | Action::SetTheme(_)
        | Action::SetScene(_) => true,
        // While typing.
        Action::DialogChar(_)
        | Action::DialogErase
        | Action::SearchChar(_)
        | Action::SearchBackspace
        | Action::SearchSubmit
        | Action::SearchCancel => false,
        // Mouse or remote forms of something a key already does.
        Action::SearchBlur
        | Action::MenuChoose(_)
        | Action::DialogChoose(_)
        | Action::MenuClose
        | Action::GalleryTab(_)
        | Action::CloseSettings
        | Action::SettingsMove(_)
        | Action::SettingsActivate(_)
        | Action::ToggleRoot(_)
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
        // Only from outside.
        | Action::KeepSearch
        | Action::PlayFound(_)
        | Action::PlayAlbum(_) => false,
    }
}

// The palette's own tests check that it lists themes and scenes.
#[test]
fn every_keyboard_action_has_a_key_or_is_in_the_palette() {
    let bound: Vec<Action> = BINDINGS.iter().map(|b| b.action).collect();
    assert!(bound.iter().all(|a| from_the_keyboard(*a)));
    assert!(BINDINGS.iter().all(|b| !b.chords().is_empty()));
    // 53 plain actions, with six sections for Go.
    assert_eq!(bound.len(), 58);
    for section in Section::ALL {
        assert!(bound.contains(&Action::Go(section)));
    }
    let distinct: HashSet<String> = bound.iter().map(|a| format!("{a:?}")).collect();
    assert_eq!(distinct.len(), bound.len());
}

#[test]
fn typing_only_edits_the_text() {
    let map = changed(&[("quit", &["Ctrl+q"])]);
    let typed = |code, mods| map.action(KeyEvent::new(code, mods), true, false);
    for binding in BINDINGS {
        for &code in binding.keys {
            let expected = match code {
                C(c) => Some(Action::SearchChar(c)),
                KeyCode::Enter | KeyCode::Down => Some(Action::SearchSubmit),
                KeyCode::Esc => Some(Action::SearchCancel),
                // Outside the search box it goes back.
                KeyCode::Backspace => Some(Action::SearchBackspace),
                _ => None,
            };
            assert_eq!(typed(code, NONE), expected, "{code:?}");
        }
    }
    for code in [C('q'), C('p'), C('b')] {
        assert_eq!(typed(code, CTRL), None, "{code:?}");
    }
}

#[test]
fn the_help_only_closes() {
    let map = Keymap::default();
    let help = |map: &Keymap, code, mods| map.action(KeyEvent::new(code, mods), false, true);
    for code in [KeyCode::Esc, C('?'), C('q')] {
        assert_eq!(help(&map, code, NONE), Some(Action::Help));
    }
    for code in [C('n'), C(' '), KeyCode::Enter, C('t')] {
        assert_eq!(help(&map, code, NONE), None);
    }
    assert_eq!(help(&map, KeyCode::Esc, ALT), None);
    // With other keys, those close it, and Esc still does.
    let map = changed(&[("help", &["F1"]), ("quit", &["Ctrl+q"])]);
    assert_eq!(help(&map, KeyCode::F(1), NONE), Some(Action::Help));
    assert_eq!(help(&map, C('q'), CTRL), Some(Action::Help));
    assert_eq!(help(&map, KeyCode::Esc, NONE), Some(Action::Help));
    assert_eq!(help(&map, C('?'), NONE), None);
}

#[test]
fn modifiers() {
    let map = Keymap::default();
    let with = |c, m, typing, help| map.action(KeyEvent::new(C(c), m), typing, help);
    for (typing, help) in [(false, false), (true, false), (false, true)] {
        assert_eq!(with('c', CTRL, typing, help), Some(Action::Quit));
    }
    assert_eq!(with('b', CTRL, false, false), Some(Action::ToggleSidebar));
    assert_eq!(
        with('b', CTRL | ALT, false, false),
        Some(Action::ToggleSidebar)
    );
    assert_eq!(with('b', CTRL, true, false), None);
    assert_eq!(with('b', CTRL, false, true), None);
    assert_eq!(with('p', CTRL, false, false), Some(Action::CommandPalette));
    assert_eq!(with('n', CTRL, false, false), None);
    assert_eq!(with('n', ALT, false, false), None);
    assert_eq!(with('G', SHIFT, false, false), Some(Action::Bottom));
    // Shift that nothing asks for changes nothing.
    assert_eq!(does(&map, KeyCode::Up, SHIFT), Some(Action::Up));
    assert_eq!(does(&map, KeyCode::Tab, SHIFT), Some(Action::FocusNext));
    assert_eq!(does(&map, KeyCode::BackTab, SHIFT), Some(Action::FocusPrev));
    assert_eq!(does(&map, KeyCode::Up, ALT), None);
}

#[test]
fn a_key_can_be_written_in_every_form() {
    let cases: [(&str, KeyCode, KeyModifiers); 33] = [
        ("y", C('y'), NONE),
        ("Y", C('Y'), NONE),
        ("Shift+y", C('Y'), NONE),
        ("Ñ", C('Ñ'), NONE),
        ("+", C('+'), NONE),
        ("Ctrl++", C('+'), CTRL),
        ("ctrl+Y", C('y'), CTRL),
        ("Alt+y", C('y'), ALT),
        ("Alt+Shift+y", C('Y'), ALT),
        ("Ctrl+Alt+y", C('y'), CTRL.union(ALT)),
        ("F1", KeyCode::F(1), NONE),
        ("f12", KeyCode::F(12), NONE),
        ("Shift+F5", KeyCode::F(5), SHIFT),
        ("Space", C(' '), NONE),
        ("Ctrl+Space", C(' '), CTRL),
        ("Shift+Space", C(' '), SHIFT),
        ("Up", KeyCode::Up, NONE),
        ("down", KeyCode::Down, NONE),
        ("Ctrl+Left", KeyCode::Left, CTRL),
        ("RIGHT", KeyCode::Right, NONE),
        ("Home", KeyCode::Home, NONE),
        ("End", KeyCode::End, NONE),
        ("PageUp", KeyCode::PageUp, NONE),
        ("PgDn", KeyCode::PageDown, NONE),
        ("Enter", KeyCode::Enter, NONE),
        ("Esc", KeyCode::Esc, NONE),
        ("Tab", KeyCode::Tab, NONE),
        ("Shift+Tab", KeyCode::BackTab, NONE),
        ("BackTab", KeyCode::BackTab, NONE),
        ("Backspace", KeyCode::Backspace, NONE),
        ("Delete", KeyCode::Delete, NONE),
        ("Insert", KeyCode::Insert, NONE),
        ("Shift+Up", KeyCode::Up, SHIFT),
    ];
    for (text, code, mods) in cases {
        assert_eq!(Chord::parse(text), Some(Chord { code, mods }), "{text}");
    }
    for text in [
        "",
        "yy",
        "F0",
        "F13",
        "Fx",
        "Hyper+y",
        "Ctrl+",
        "Shift+1",
        "Ctrl+Shift+y",
        "\n",
        "día",
    ] {
        assert_eq!(Chord::parse(text), None, "{text}");
    }
}

#[test]
fn a_change_replaces_the_keys_of_that_action_only() {
    let map = changed(&[
        ("next", &["Ctrl+n", "F9", "F9"]),
        ("previous", &["n"]),
        ("shuffle", &[]),
        ("go_queue", &["Alt+5"]),
        ("top", &["Shift+Up"]),
    ]);
    assert_eq!(does(&map, C('n'), CTRL), Some(Action::Next));
    assert_eq!(does(&map, KeyCode::F(9), NONE), Some(Action::Next));
    assert_eq!(does(&map, C('n'), NONE), Some(Action::Previous));
    assert_eq!(does(&map, C('p'), NONE), None);
    assert_eq!(does(&map, C('z'), NONE), None);
    assert_eq!(does(&map, C('5'), ALT), Some(Action::Go(Section::Queue)));
    // An exact binding wins over dropping Shift.
    assert_eq!(does(&map, KeyCode::Up, SHIFT), Some(Action::Top));
    assert_eq!(does(&map, KeyCode::Up, NONE), Some(Action::Up));
    assert_eq!(does(&map, C('r'), NONE), Some(Action::Repeat));
    assert_eq!(label_of(&map, Action::Next, Lang::Es), "Ctrl+N F9");
    assert_eq!(label_of(&map, Action::Shuffle, Lang::Es), "—");
    assert_eq!(label_of(&map, Action::Top, Lang::Es), "Mayús+↑");
    assert_eq!(label_of(&map, Action::Top, Lang::En), "Shift+↑");
}

#[test]
fn every_named_key_has_a_name() {
    let keys = [
        "Space",
        "Up",
        "Down",
        "Left",
        "Right",
        "Enter",
        "Backspace",
        "Esc",
        "Tab",
        "BackTab",
        "PageUp",
        "PageDown",
        "Home",
        "End",
        "Delete",
        "Insert",
        "F2",
        "Alt+y",
    ];
    // The actions those keys belong to give them up.
    let mut table: Vec<(&str, &[&str])> = [
        "back",
        "enter",
        "up",
        "down",
        "top",
        "bottom",
        "page_up",
        "page_down",
        "focus_next",
        "focus_prev",
        "play_pause",
        "remove",
    ]
    .map(|name| (name, &[] as &[&str]))
    .into();
    table.push(("next", &keys));
    let map = changed(&table);
    assert_eq!(
        label_of(&map, Action::Next, Lang::Es),
        "Espacio ↑ ↓ ← → ⏎ ⌫ Esc Tab Mayús+Tab RePág AvPág Inicio Fin Supr Ins F2 Alt+y"
    );
    assert_eq!(
        label_of(&map, Action::Next, Lang::En),
        "Space ↑ ↓ ← → ⏎ ⌫ Esc Tab Shift+Tab PgUp PgDn Home End Del Ins F2 Alt+y"
    );
}

#[test]
fn ctrl_c_always_quits_and_is_nobody_elses() {
    let map = changed(&[("quit", &[])]);
    assert_eq!(does(&map, C('c'), CTRL), Some(Action::Quit));
    assert_eq!(does(&map, C('q'), NONE), None);
    assert_eq!(label_of(&map, Action::Quit, Lang::Es), "Ctrl+C");
    let map = changed(&[("quit", &["Ctrl+C", "x"]), ("motion", &[])]);
    assert_eq!(label_of(&map, Action::Quit, Lang::En), "x Ctrl+C");
    for key in ["Ctrl+c", "Ctrl+Alt+c"] {
        let error = keymap(&[("next", &[key])]).err();
        assert_eq!(error, Some(KeymapError::Reserved("next")), "{key}");
    }
}

#[test]
fn mistakes_are_told_with_the_names_involved() {
    let cases = [
        (
            keymap(&[("nxt", &["n"])]).err(),
            KeymapError::UnknownAction("nxt".into()),
            ["`nxt`", "command_palette"],
        ),
        (
            keymap(&[("next", &["Hyper+n"])]).err(),
            KeymapError::UnknownKey {
                action: "next".into(),
                key: "Hyper+n".into(),
            },
            ["`Hyper+n`", "`next`"],
        ),
        // Against a default key.
        (
            keymap(&[("next", &["p"])]).err(),
            KeymapError::Conflict {
                key: "p".into(),
                first: "next",
                second: "previous",
            },
            ["`next`", "`previous`"],
        ),
        // Between two changes, however they are written.
        (
            keymap(&[("help", &["shift+y"]), ("quit", &["Y"])]).err(),
            KeymapError::Conflict {
                key: "Y".into(),
                first: "help",
                second: "quit",
            },
            ["`help`", "`quit`"],
        ),
        (
            keymap(&[("help", &["Ctrl+B"])]).err(),
            KeymapError::Conflict {
                key: "Ctrl+B".into(),
                first: "toggle_library",
                second: "help",
            },
            ["`toggle_library`", "`help`"],
        ),
        (
            keymap(&[("help", &["Ctrl+c"])]).err(),
            KeymapError::Reserved("help"),
            ["Ctrl+C", "`help`"],
        ),
    ];
    for (got, expected, named) in cases {
        assert_eq!(got.as_ref(), Some(&expected));
        for lang in [Lang::Es, Lang::En] {
            let message = expected.message(lang);
            assert!(message.starts_with("[keys]"), "{message}");
            for name in named {
                assert!(message.contains(name), "{name}: {message}");
            }
        }
    }
    // Swapping two keys is no conflict.
    let map = changed(&[("next", &["p"]), ("previous", &["n"])]);
    assert_eq!(does(&map, C('p'), NONE), Some(Action::Next));
}

#[test]
fn hints_name_the_keys_in_use() {
    let map = Keymap::default();
    assert_eq!(
        map.fill(Text::GalleryTitle, Lang::Es),
        "Galería — Enter elige · Tab cambia · Esc cierra"
    );
    assert_eq!(map.fill(Text::HelpHint, Lang::En), " ? help");
    assert_eq!(map.fill(Text::ScanButton, Lang::En), "[ Scan library (S) ]");
    let map = changed(&[
        ("enter", &["F2", "Ctrl+e"]),
        ("back", &["x", "Esc"]),
        ("motion", &[]),
        ("append", &[]),
    ]);
    assert_eq!(map.fill(Text::RetryHint, Lang::En), "F2 to retry");
    assert_eq!(
        map.fill(Text::SettingsTitle, Lang::En),
        "Settings — F2 changes · Esc closes"
    );
    assert!(map.fill(Text::QueueEmpty, Lang::Es).contains("«—»"));
    assert_eq!(
        map.hint(Action::Search, C('/'), Lang::Es).as_deref(),
        Some("/")
    );
}
