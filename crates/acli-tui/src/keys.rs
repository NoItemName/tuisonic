//! Key bindings, kept in one table so they can become configurable.

use acli_app::{Action, Section};
use acli_domain::{Lang, Text};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// How the keys of a binding are shown in the help.
#[derive(Clone, Copy)]
enum Label {
    /// The same in every language.
    Keys(&'static str),
    /// Keys whose names are translated.
    Named(Text),
}

/// Keys bound to one action.
pub(crate) struct Binding {
    /// Any of these keys triggers the action.
    pub(crate) keys: &'static [KeyCode],
    label: Label,
    /// The action.
    pub(crate) action: Action,
    /// Help text.
    pub(crate) help: Text,
}

impl Binding {
    /// How the keys are shown in the help.
    pub(crate) fn label(&self, lang: Lang) -> &'static str {
        match self.label {
            Label::Keys(keys) => keys,
            Label::Named(name) => name.get(lang),
        }
    }
}

const fn bind(
    keys: &'static [KeyCode],
    label: &'static str,
    action: Action,
    help: Text,
) -> Binding {
    Binding {
        keys,
        label: Label::Keys(label),
        action,
        help,
    }
}

const fn named(keys: &'static [KeyCode], label: Text, action: Action, help: Text) -> Binding {
    Binding {
        keys,
        label: Label::Named(label),
        action,
        help,
    }
}

use KeyCode::Char as C;

/// The default bindings.
pub(crate) const BINDINGS: &[Binding] = &[
    bind(&[C('k'), KeyCode::Up], "k ↑", Action::Up, Text::Up),
    bind(&[C('j'), KeyCode::Down], "j ↓", Action::Down, Text::Down),
    bind(&[C('g'), KeyCode::Home], "g", Action::Top, Text::Top),
    bind(&[C('G'), KeyCode::End], "G", Action::Bottom, Text::Bottom),
    named(
        &[KeyCode::PageUp],
        Text::KeyPageUp,
        Action::PageUp,
        Text::PageUp,
    ),
    named(
        &[KeyCode::PageDown],
        Text::KeyPageDown,
        Action::PageDown,
        Text::PageDown,
    ),
    bind(
        &[C('h'), KeyCode::Esc, KeyCode::Left, KeyCode::Backspace],
        "h Esc ← ⌫",
        Action::Back,
        Text::Back,
    ),
    bind(
        &[C('l'), KeyCode::Right, KeyCode::Enter],
        "l → ⏎",
        Action::Enter,
        Text::Enter,
    ),
    bind(&[KeyCode::Tab], "Tab", Action::FocusNext, Text::FocusNext),
    named(
        &[KeyCode::BackTab],
        Text::KeyBackTab,
        Action::FocusPrev,
        Text::FocusPrev,
    ),
    bind(&[C('1')], "1", Action::Go(Section::Artists), Text::Artists),
    bind(&[C('2')], "2", Action::Go(Section::Albums), Text::Albums),
    bind(&[C('3')], "3", Action::Go(Section::Random), Text::Random),
    bind(
        &[C('4')],
        "4",
        Action::Go(Section::Playlists),
        Text::Playlists,
    ),
    bind(&[C('5')], "5", Action::Go(Section::Queue), Text::Queue),
    named(
        &[C(' ')],
        Text::KeySpace,
        Action::PlayPause,
        Text::PlayPause,
    ),
    bind(&[C('n')], "n", Action::Next, Text::Next),
    bind(&[C('p')], "p", Action::Previous, Text::Previous),
    bind(&[C(',')], ",", Action::SeekBack, Text::SeekBack),
    bind(&[C('.')], ".", Action::SeekForward, Text::SeekForward),
    bind(&[C('-')], "-", Action::VolumeDown, Text::VolumeDown),
    bind(&[C('+'), C('=')], "+ =", Action::VolumeUp, Text::VolumeUp),
    bind(&[C('z')], "z", Action::Shuffle, Text::Shuffle),
    bind(&[C('r')], "r", Action::Repeat, Text::Repeat),
    bind(&[C('a')], "a", Action::Append, Text::Append),
    bind(&[C('A')], "A", Action::PlayNext, Text::PlayNext),
    bind(
        &[C('d'), KeyCode::Delete],
        "d",
        Action::Remove,
        Text::Remove,
    ),
    bind(&[C('/')], "/", Action::Search, Text::Search),
    bind(&[C('t')], "t Ctrl+B", Action::ToggleSidebar, Text::Library),
    bind(&[C('e')], "e", Action::ToggleStage, Text::ToggleStage),
    bind(&[C('b')], "b", Action::Ambient, Text::Ambient),
    bind(&[C('m')], "m", Action::Gallery, Text::Gallery),
    bind(&[C('M')], "M", Action::ShuffleArt, Text::ShuffleArt),
    bind(&[C('v')], "v", Action::CycleViz, Text::CycleViz),
    bind(
        &[C('V'), C('F'), C('f')],
        "V F",
        Action::FullScreen,
        Text::FullScreen,
    ),
    bind(&[C('x')], "x", Action::CycleMotion, Text::CycleMotion),
    bind(&[C('c')], "c", Action::ToggleCover, Text::ToggleCover),
    bind(&[C('y')], "y", Action::Lyrics, Text::Lyrics),
    bind(&[C('B')], "B", Action::ToggleBrowse, Text::ToggleBrowse),
    bind(&[C('S')], "S", Action::ScanLibrary, Text::ScanLibrary),
    bind(&[C('o')], "o", Action::OpenSettings, Text::Settings),
    bind(&[C('?')], "?", Action::Help, Text::Help),
    bind(&[C('q')], "q Ctrl+C", Action::Quit, Text::Quit),
];

/// Translates a key press. While `typing`, keys only edit the search text.
pub(crate) fn action(key: KeyEvent, typing: bool, help: bool) -> Option<Action> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            C('c') => Some(Action::Quit),
            C('b') if !typing && !help => Some(Action::ToggleSidebar),
            _ => None,
        };
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    if typing {
        return match key.code {
            C(c) => Some(Action::SearchChar(c)),
            KeyCode::Backspace => Some(Action::SearchBackspace),
            KeyCode::Enter | KeyCode::Down => Some(Action::SearchSubmit),
            KeyCode::Esc => Some(Action::SearchCancel),
            _ => None,
        };
    }
    if help {
        return matches!(key.code, KeyCode::Esc | C('?') | C('q')).then_some(Action::Help);
    }
    BINDINGS
        .iter()
        .find(|b| b.keys.contains(&key.code))
        .map(|b| b.action)
}

#[cfg(test)]
mod tests;
