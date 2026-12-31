//! Key bindings: the default table and the `[keys]` changes made over it.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tuisonic_app::{Action, Section};
use tuisonic_domain::{Lang, Text, key_conflict, key_reserved, unknown_key, unknown_key_action};

/// How the default keys of a binding are shown in the help.
#[derive(Clone, Copy)]
enum Label {
    /// The same in every language.
    Keys(&'static str),
    /// Keys whose names are translated.
    Named(Text),
}

/// Keys bound to one action by default.
pub(crate) struct Binding {
    /// The action's name in `[keys]`.
    pub(crate) name: &'static str,
    /// Any of these keys triggers the action.
    pub(crate) keys: &'static [KeyCode],
    /// Letters that trigger it together with Ctrl.
    ctrl: &'static [char],
    label: Label,
    /// The action.
    pub(crate) action: Action,
    /// Help text.
    pub(crate) help: Text,
}

impl Binding {
    /// How the default keys are shown in the help.
    pub(crate) fn label(&self, lang: Lang) -> &'static str {
        match self.label {
            Label::Keys(keys) => keys,
            Label::Named(name) => name.get(lang),
        }
    }

    const fn ctrl(mut self, letters: &'static [char]) -> Self {
        self.ctrl = letters;
        self
    }

    fn chords(&self) -> Vec<Chord> {
        let plain = self.keys.iter().map(|&code| Chord {
            code,
            mods: KeyModifiers::NONE,
        });
        let ctrl = self.ctrl.iter().map(|&c| Chord {
            code: C(c),
            mods: KeyModifiers::CONTROL,
        });
        plain.chain(ctrl).collect()
    }
}

const fn bind(
    name: &'static str,
    keys: &'static [KeyCode],
    label: &'static str,
    action: Action,
    help: Text,
) -> Binding {
    Binding {
        name,
        keys,
        ctrl: &[],
        label: Label::Keys(label),
        action,
        help,
    }
}

const fn named(
    name: &'static str,
    keys: &'static [KeyCode],
    label: Text,
    action: Action,
    help: Text,
) -> Binding {
    Binding {
        name,
        keys,
        ctrl: &[],
        label: Label::Named(label),
        action,
        help,
    }
}

use KeyCode::Char as C;

/// The default bindings.
pub(crate) const BINDINGS: &[Binding] = &[
    bind("up", &[C('k'), KeyCode::Up], "k ↑", Action::Up, Text::Up),
    bind(
        "down",
        &[C('j'), KeyCode::Down],
        "j ↓",
        Action::Down,
        Text::Down,
    ),
    bind("top", &[C('g'), KeyCode::Home], "g", Action::Top, Text::Top),
    bind(
        "bottom",
        &[C('G'), KeyCode::End],
        "G",
        Action::Bottom,
        Text::Bottom,
    ),
    named(
        "page_up",
        &[KeyCode::PageUp],
        Text::KeyPageUp,
        Action::PageUp,
        Text::PageUp,
    ),
    named(
        "page_down",
        &[KeyCode::PageDown],
        Text::KeyPageDown,
        Action::PageDown,
        Text::PageDown,
    ),
    bind(
        "back",
        &[C('h'), KeyCode::Esc, KeyCode::Left, KeyCode::Backspace],
        "h Esc ← ⌫",
        Action::Back,
        Text::Back,
    ),
    bind(
        "enter",
        &[C('l'), KeyCode::Right, KeyCode::Enter],
        "l → ⏎",
        Action::Enter,
        Text::Enter,
    ),
    bind(
        "focus_next",
        &[KeyCode::Tab],
        "Tab",
        Action::FocusNext,
        Text::FocusNext,
    ),
    named(
        "focus_prev",
        &[KeyCode::BackTab],
        Text::KeyBackTab,
        Action::FocusPrev,
        Text::FocusPrev,
    ),
    bind(
        "go_artists",
        &[C('1')],
        "1",
        Action::Go(Section::Artists),
        Text::Artists,
    ),
    bind(
        "go_albums",
        &[C('2')],
        "2",
        Action::Go(Section::Albums),
        Text::Albums,
    ),
    bind(
        "go_random",
        &[C('3')],
        "3",
        Action::Go(Section::Random),
        Text::Random,
    ),
    bind(
        "go_playlists",
        &[C('4')],
        "4",
        Action::Go(Section::Playlists),
        Text::Playlists,
    ),
    bind(
        "go_queue",
        &[C('5')],
        "5",
        Action::Go(Section::Queue),
        Text::Queue,
    ),
    bind(
        "go_favorites",
        &[C('6')],
        "6",
        Action::Go(Section::Favorites),
        Text::Favorites,
    ),
    named(
        "play_pause",
        &[C(' ')],
        Text::KeySpace,
        Action::PlayPause,
        Text::PlayPause,
    ),
    bind("next", &[C('n')], "n", Action::Next, Text::Next),
    bind("previous", &[C('p')], "p", Action::Previous, Text::Previous),
    bind(
        "seek_back",
        &[C(',')],
        ",",
        Action::SeekBack,
        Text::SeekBack,
    ),
    bind(
        "seek_forward",
        &[C('.')],
        ".",
        Action::SeekForward,
        Text::SeekForward,
    ),
    bind(
        "volume_down",
        &[C('-')],
        "-",
        Action::VolumeDown,
        Text::VolumeDown,
    ),
    bind(
        "volume_up",
        &[C('+'), C('=')],
        "+ =",
        Action::VolumeUp,
        Text::VolumeUp,
    ),
    bind("shuffle", &[C('z')], "z", Action::Shuffle, Text::Shuffle),
    bind("repeat", &[C('r')], "r", Action::Repeat, Text::Repeat),
    bind("append", &[C('a')], "a", Action::Append, Text::Append),
    bind(
        "play_next",
        &[C('A')],
        "A",
        Action::PlayNext,
        Text::PlayNext,
    ),
    bind(
        "remove",
        &[C('d'), KeyCode::Delete],
        "d",
        Action::Remove,
        Text::Remove,
    ),
    bind(
        "context_menu",
        &[C('i')],
        "i",
        Action::ContextMenu,
        Text::RowMenu,
    ),
    bind(
        "favorite",
        &[C('s')],
        "s",
        Action::ToggleFavorite,
        Text::ToggleFavorite,
    ),
    bind(
        "favorite_playing",
        &[C('*')],
        "*",
        Action::FavoritePlaying,
        Text::FavoritePlaying,
    ),
    bind("rate", &[C('R')], "R", Action::Rate, Text::RateRow),
    bind(
        "playlist_add",
        &[C('P')],
        "P",
        Action::AddToPlaylist,
        Text::AddToList,
    ),
    bind(
        "playlist_add_queue",
        &[C('Q')],
        "Q",
        Action::AddQueueToPlaylist,
        Text::AddQueueToList,
    ),
    bind(
        "playlist_new",
        &[C('N')],
        "N",
        Action::NewPlaylist,
        Text::NewList,
    ),
    bind(
        "playlist_rename",
        &[C('E')],
        "E",
        Action::RenamePlaylist,
        Text::RenameList,
    ),
    bind(
        "playlist_delete",
        &[C('D')],
        "D",
        Action::DeletePlaylist,
        Text::DeleteList,
    ),
    bind(
        "playlist_remove",
        &[C('X')],
        "X",
        Action::RemoveFromPlaylist,
        Text::RemoveFromList,
    ),
    bind("move_up", &[C('K')], "K", Action::MoveUp, Text::MoveUp),
    bind(
        "move_down",
        &[C('J')],
        "J",
        Action::MoveDown,
        Text::MoveDown,
    ),
    bind("search", &[C('/')], "/", Action::Search, Text::Search),
    bind(
        "toggle_library",
        &[C('t')],
        "t Ctrl+B",
        Action::ToggleSidebar,
        Text::Library,
    )
    .ctrl(&['b']),
    bind(
        "toggle_stage",
        &[C('e')],
        "e",
        Action::ToggleStage,
        Text::ToggleStage,
    ),
    bind("ambient", &[C('b')], "b", Action::Ambient, Text::Ambient),
    bind("gallery", &[C('m')], "m", Action::Gallery, Text::Gallery),
    bind(
        "shuffle_art",
        &[C('M')],
        "M",
        Action::ShuffleArt,
        Text::ShuffleArt,
    ),
    bind(
        "visualiser",
        &[C('v')],
        "v",
        Action::CycleViz,
        Text::CycleViz,
    ),
    bind(
        "full_screen",
        &[C('V'), C('F'), C('f')],
        "V F",
        Action::FullScreen,
        Text::FullScreen,
    ),
    bind(
        "motion",
        &[C('x')],
        "x",
        Action::CycleMotion,
        Text::CycleMotion,
    ),
    bind(
        "toggle_cover",
        &[C('c')],
        "c",
        Action::ToggleCover,
        Text::ToggleCover,
    ),
    bind("lyrics", &[C('y')], "y", Action::Lyrics, Text::Lyrics),
    bind(
        "toggle_words",
        &[C('w')],
        "w",
        Action::ToggleWords,
        Text::ToggleWords,
    ),
    bind(
        "toggle_browse",
        &[C('B')],
        "B",
        Action::ToggleBrowse,
        Text::ToggleBrowse,
    ),
    bind(
        "scan_library",
        &[C('S')],
        "S",
        Action::ScanLibrary,
        Text::ScanLibrary,
    ),
    bind(
        "settings",
        &[C('o')],
        "o",
        Action::OpenSettings,
        Text::Settings,
    ),
    bind(
        "command_palette",
        &[],
        "Ctrl+P",
        Action::CommandPalette,
        Text::CommandPalette,
    )
    .ctrl(&['p']),
    bind("help", &[C('?')], "?", Action::Help, Text::Help),
    bind("quit", &[C('q')], "q Ctrl+C", Action::Quit, Text::Quit),
];

/// A key with the modifiers that matter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Chord {
    code: KeyCode,
    mods: KeyModifiers,
}

impl Chord {
    /// A chord as written in `[keys]`: `x`, `Ctrl+x`, `Shift+F5`, `PageUp`…
    fn parse(text: &str) -> Option<Self> {
        const MODIFIERS: [(&str, KeyModifiers); 3] = [
            ("ctrl+", KeyModifiers::CONTROL),
            ("alt+", KeyModifiers::ALT),
            ("shift+", KeyModifiers::SHIFT),
        ];
        let mut rest = text;
        let mut mods = KeyModifiers::NONE;
        while let Some((prefix, modifier)) = MODIFIERS.iter().find(|(prefix, _)| {
            // Something must be left to be the key.
            rest.len() > prefix.len()
                && rest
                    .get(..prefix.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        }) {
            mods |= *modifier;
            rest = &rest[prefix.len()..];
        }
        let mut chars = rest.chars();
        let code = match (chars.next(), chars.next()) {
            (Some(c), None) if !c.is_control() => C(c),
            _ => named_key(&rest.to_ascii_lowercase())?,
        };
        Self { code, mods }.normalised()
    }

    /// The form terminals report; `None` if they cannot tell this one apart.
    fn normalised(mut self) -> Option<Self> {
        let shift = self.mods.contains(KeyModifiers::SHIFT);
        let ctrl = self.mods.contains(KeyModifiers::CONTROL);
        match self.code {
            C(c) => {
                if ctrl {
                    if shift {
                        return None;
                    }
                    self.code = C(c.to_ascii_lowercase());
                } else if shift && c != ' ' {
                    if !c.is_alphabetic() {
                        return None;
                    }
                    self.code = C(c.to_uppercase().next().unwrap_or(c));
                    self.mods -= KeyModifiers::SHIFT;
                }
            }
            KeyCode::Tab if shift => {
                self.code = KeyCode::BackTab;
                self.mods -= KeyModifiers::SHIFT;
            }
            KeyCode::BackTab => self.mods -= KeyModifiers::SHIFT,
            _ => {}
        }
        Some(self)
    }

    /// The key's name; `symbols` picks the short form used in the help.
    fn name(self, lang: Lang, symbols: bool) -> String {
        let mut name = String::new();
        if self.mods.contains(KeyModifiers::CONTROL) {
            name.push_str("Ctrl+");
        }
        if self.mods.contains(KeyModifiers::ALT) {
            name.push_str("Alt+");
        }
        if self.mods.contains(KeyModifiers::SHIFT) {
            name.push_str(Text::KeyShift.get(lang));
            name.push('+');
        }
        let key = match self.code {
            C(' ') => Text::KeySpace.get(lang).into(),
            C(c) if self.mods.contains(KeyModifiers::CONTROL) => c.to_uppercase().to_string(),
            C(c) => c.to_string(),
            KeyCode::Up => "↑".into(),
            KeyCode::Down => "↓".into(),
            KeyCode::Left => "←".into(),
            KeyCode::Right => "→".into(),
            KeyCode::Enter if symbols => "⏎".into(),
            KeyCode::Enter => "Enter".into(),
            KeyCode::Backspace => "⌫".into(),
            KeyCode::Esc => "Esc".into(),
            KeyCode::Tab => "Tab".into(),
            KeyCode::BackTab => Text::KeyBackTab.get(lang).into(),
            KeyCode::PageUp => Text::KeyPageUp.get(lang).into(),
            KeyCode::PageDown => Text::KeyPageDown.get(lang).into(),
            KeyCode::Home => Text::KeyHome.get(lang).into(),
            KeyCode::End => Text::KeyEnd.get(lang).into(),
            KeyCode::Delete => Text::KeyDelete.get(lang).into(),
            KeyCode::Insert => "Ins".into(),
            KeyCode::F(n) => format!("F{n}"),
            other => format!("{other:?}"),
        };
        name.push_str(&key);
        name
    }
}

/// The keys that are written by name, in lower case.
fn named_key(name: &str) -> Option<KeyCode> {
    Some(match name {
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "pgup" => KeyCode::PageUp,
        "pagedown" | "pgdn" => KeyCode::PageDown,
        "enter" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "backspace" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "insert" | "ins" => KeyCode::Insert,
        "space" => C(' '),
        _ => {
            let n: u8 = name.strip_prefix('f')?.parse().ok()?;
            return (1..=12).contains(&n).then_some(KeyCode::F(n));
        }
    })
}

/// Why a `[keys]` table cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub enum KeymapError {
    /// There is no action with this name.
    UnknownAction(String),
    /// Not a key that can be bound.
    UnknownKey {
        /// Action it was written for.
        action: String,
        /// What was written.
        key: String,
    },
    /// One key for two actions.
    Conflict {
        /// The key.
        key: String,
        /// One of the actions.
        first: &'static str,
        /// The other one.
        second: &'static str,
    },
    /// Ctrl+C was given to something other than quitting.
    Reserved(&'static str),
}

impl KeymapError {
    /// The message for the user in `lang`.
    pub fn message(&self, lang: Lang) -> String {
        match self {
            Self::UnknownAction(name) => {
                let valid: Vec<&str> = BINDINGS.iter().map(|b| b.name).collect();
                unknown_key_action(lang, name, &valid.join(", "))
            }
            Self::UnknownKey { action, key } => unknown_key(lang, action, key),
            Self::Conflict { key, first, second } => key_conflict(lang, key, first, second),
            Self::Reserved(action) => key_reserved(lang, action),
        }
    }
}

/// Actions listed on one line of the help, under the text of the group: the
/// smallest terminal has no room for a line each.
const GROUPS: [(&[Action], Text); 4] = [
    (
        &[
            Action::AddToPlaylist,
            Action::AddQueueToPlaylist,
            Action::NewPlaylist,
        ],
        Text::HelpListAdd,
    ),
    (
        &[Action::RenamePlaylist, Action::DeletePlaylist],
        Text::HelpListManage,
    ),
    (
        &[Action::RemoveFromPlaylist, Action::MoveUp, Action::MoveDown],
        Text::HelpListEntry,
    ),
    (&[Action::Lyrics, Action::ToggleWords], Text::HelpLyrics),
];

/// One action and the keys it has now.
pub(crate) struct Bound {
    /// Its default entry.
    pub(crate) binding: &'static Binding,
    chords: Vec<Chord>,
}

impl Bound {
    /// How the keys are shown in the help and the palette.
    pub(crate) fn label(&self, lang: Lang) -> String {
        if self.chords == self.binding.chords() {
            return self.binding.label(lang).into();
        }
        let mut names: Vec<String> = self.chords.iter().map(|c| c.name(lang, true)).collect();
        if self.binding.action == Action::Quit {
            names.push("Ctrl+C".into());
        }
        if names.is_empty() {
            return "—".into();
        }
        names.join(" ")
    }
}

/// The keys in use.
pub struct Keymap {
    bound: Vec<Bound>,
}

impl Default for Keymap {
    fn default() -> Self {
        let bound = BINDINGS
            .iter()
            .map(|binding| Bound {
                binding,
                chords: binding.chords(),
            })
            .collect();
        Self { bound }
    }
}

impl Keymap {
    /// The default keys with the changes of a `[keys]` table: action names to
    /// the keys that replace theirs, none to leave an action without keys.
    pub fn new(changes: &BTreeMap<String, Vec<String>>) -> Result<Self, KeymapError> {
        let mut map = Self::default();
        for (name, keys) in changes {
            let Some(bound) = map.bound.iter_mut().find(|b| b.binding.name == name) else {
                return Err(KeymapError::UnknownAction(name.clone()));
            };
            bound.chords.clear();
            for key in keys {
                let Some(chord) = Chord::parse(key) else {
                    return Err(KeymapError::UnknownKey {
                        action: name.clone(),
                        key: key.clone(),
                    });
                };
                if chord.code == C('c') && chord.mods.contains(KeyModifiers::CONTROL) {
                    // It always quits, so asking for that changes nothing.
                    if bound.binding.action != Action::Quit {
                        return Err(KeymapError::Reserved(bound.binding.name));
                    }
                } else if !bound.chords.contains(&chord) {
                    bound.chords.push(chord);
                }
            }
        }
        for (i, first) in map.bound.iter().enumerate() {
            for second in &map.bound[i + 1..] {
                if let Some(chord) = first.chords.iter().find(|c| second.chords.contains(c)) {
                    return Err(KeymapError::Conflict {
                        key: chord.name(Lang::En, false),
                        first: first.binding.name,
                        second: second.binding.name,
                    });
                }
            }
        }
        Ok(map)
    }

    /// Every action with its keys, in the order of the help.
    pub(crate) fn bound(&self) -> &[Bound] {
        &self.bound
    }

    /// The lines of the help: the keys, the text and, for a line of its own,
    /// the action.
    pub(crate) fn help_lines(&self, lang: Lang) -> Vec<(String, Text, Option<Action>)> {
        let mut lines = Vec::new();
        for bound in &self.bound {
            let action = bound.binding.action;
            let group = GROUPS.iter().find(|(of, _)| of.contains(&action));
            let Some((of, text)) = group else {
                lines.push((bound.label(lang), bound.binding.help, Some(action)));
                continue;
            };
            // The whole group goes where its first action is.
            if of.first() == Some(&action) {
                let labels: Vec<String> = self
                    .bound
                    .iter()
                    .filter(|b| of.contains(&b.binding.action))
                    .map(|b| b.label(lang))
                    .collect();
                lines.push((labels.join(" "), *text, None));
            }
        }
        lines
    }

    /// The action of a key. Modifiers a binding does not ask for are dropped:
    /// Shift always, Alt only next to Ctrl.
    fn find(&self, key: KeyEvent) -> Option<Action> {
        let mut mods =
            key.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
        if matches!(key.code, C(_) | KeyCode::BackTab) {
            mods -= KeyModifiers::SHIFT;
        }
        let ctrl = mods & KeyModifiers::CONTROL;
        let fallback = (!ctrl.is_empty()).then_some(ctrl);
        [Some(mods), Some(mods - KeyModifiers::SHIFT), fallback]
            .into_iter()
            .flatten()
            .find_map(|mods| {
                let chord = Chord {
                    code: key.code,
                    mods,
                };
                self.bound.iter().find(|b| b.chords.contains(&chord))
            })
            .map(|b| b.binding.action)
    }

    /// Translates a key press. While `typing`, keys only edit the search text.
    pub(crate) fn action(&self, key: KeyEvent, typing: bool, help: bool) -> Option<Action> {
        let modified = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == C('c') {
            return Some(Action::Quit);
        }
        if typing {
            return match key.code {
                _ if modified => None,
                C(c) => Some(Action::SearchChar(c)),
                KeyCode::Backspace => Some(Action::SearchBackspace),
                KeyCode::Enter | KeyCode::Down => Some(Action::SearchSubmit),
                KeyCode::Esc => Some(Action::SearchCancel),
                _ => None,
            };
        }
        let found = self.find(key);
        if help {
            // Esc closes it whatever the keys are.
            let closes = (key.code == KeyCode::Esc && !modified)
                || matches!(found, Some(Action::Help | Action::Quit));
            return closes.then_some(Action::Help);
        }
        found
    }

    /// The key to name in a hint: `usual` if it still does `action`, else the
    /// first one bound, if any.
    pub(crate) fn hint(&self, action: Action, usual: KeyCode, lang: Lang) -> Option<String> {
        let bound = self.bound.iter().find(|b| b.binding.action == action)?;
        let mut chords = bound.chords.iter();
        let chord = chords
            .clone()
            .find(|c| c.code == usual && c.mods.is_empty())
            .or_else(|| chords.next())?;
        Some(chord.name(lang, false))
    }

    /// `text` with its `{key}` marks replaced by the keys in use.
    pub(crate) fn fill(&self, text: Text, lang: Lang) -> String {
        const MARKS: [(&str, Action, KeyCode); 8] = [
            ("{enter}", Action::Enter, KeyCode::Enter),
            ("{back}", Action::Back, KeyCode::Esc),
            ("{tab}", Action::FocusNext, KeyCode::Tab),
            ("{append}", Action::Append, C('a')),
            ("{settings}", Action::OpenSettings, C('o')),
            ("{scan}", Action::ScanLibrary, C('S')),
            ("{help}", Action::Help, C('?')),
            ("{lyrics}", Action::Lyrics, C('y')),
        ];
        let mut out = text.get(lang).to_owned();
        for (mark, action, usual) in MARKS {
            if out.contains(mark) {
                let key = self.hint(action, usual, lang);
                out = out.replace(mark, key.as_deref().unwrap_or("—"));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
