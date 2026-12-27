//! Key bindings, kept in one table so they can become configurable.

use acli_app::{Action, Section};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Keys bound to one action.
pub(crate) struct Binding {
    /// Any of these keys triggers the action.
    pub(crate) keys: &'static [KeyCode],
    /// How the keys are shown in the help.
    pub(crate) label: &'static str,
    /// The action.
    pub(crate) action: Action,
    /// Help text.
    pub(crate) help: &'static str,
}

const fn bind(
    keys: &'static [KeyCode],
    label: &'static str,
    action: Action,
    help: &'static str,
) -> Binding {
    Binding {
        keys,
        label,
        action,
        help,
    }
}

use KeyCode::Char as C;

/// The default bindings.
pub(crate) const BINDINGS: &[Binding] = &[
    bind(&[C('k'), KeyCode::Up], "k ↑", Action::Up, "Subir"),
    bind(&[C('j'), KeyCode::Down], "j ↓", Action::Down, "Bajar"),
    bind(
        &[C('g'), KeyCode::Home],
        "g",
        Action::Top,
        "Ir al principio",
    ),
    bind(&[C('G'), KeyCode::End], "G", Action::Bottom, "Ir al final"),
    bind(&[KeyCode::PageUp], "RePág", Action::PageUp, "Página arriba"),
    bind(
        &[KeyCode::PageDown],
        "AvPág",
        Action::PageDown,
        "Página abajo",
    ),
    bind(
        &[C('h'), KeyCode::Esc, KeyCode::Left],
        "h Esc ←",
        Action::Back,
        "Volver / cerrar",
    ),
    bind(
        &[C('l'), KeyCode::Right, KeyCode::Enter],
        "l → ⏎",
        Action::Enter,
        "Entrar / reproducir",
    ),
    bind(&[KeyCode::Tab], "Tab", Action::FocusNext, "Panel siguiente"),
    bind(
        &[KeyCode::BackTab],
        "Mayús+Tab",
        Action::FocusPrev,
        "Panel anterior",
    ),
    bind(&[C('1')], "1", Action::Go(Section::Artists), "Artistas"),
    bind(&[C('2')], "2", Action::Go(Section::Albums), "Álbumes"),
    bind(&[C('3')], "3", Action::Go(Section::Random), "Aleatorio"),
    bind(&[C('4')], "4", Action::Go(Section::Playlists), "Playlists"),
    bind(&[C('5')], "5", Action::Go(Section::Queue), "Cola"),
    bind(&[C(' ')], "Espacio", Action::PlayPause, "Pausar / seguir"),
    bind(&[C('n')], "n", Action::Next, "Siguiente"),
    bind(&[C('p')], "p", Action::Previous, "Anterior / reiniciar"),
    bind(&[C(',')], ",", Action::SeekBack, "Retroceder 10 s"),
    bind(&[C('.')], ".", Action::SeekForward, "Avanzar 10 s"),
    bind(&[C('-')], "-", Action::VolumeDown, "Bajar volumen"),
    bind(&[C('+'), C('=')], "+ =", Action::VolumeUp, "Subir volumen"),
    bind(&[C('z')], "z", Action::Shuffle, "Mezcla"),
    bind(&[C('r')], "r", Action::Repeat, "Repetición"),
    bind(&[C('a')], "a", Action::Append, "Encolar al final"),
    bind(
        &[C('A')],
        "A",
        Action::PlayNext,
        "Reproducir a continuación",
    ),
    bind(
        &[C('d'), KeyCode::Delete],
        "d",
        Action::Remove,
        "Quitar de la cola",
    ),
    bind(&[C('/')], "/", Action::Search, "Buscar"),
    bind(&[C('t')], "t Ctrl+B", Action::ToggleSidebar, "Biblioteca"),
    bind(
        &[C('e')],
        "e",
        Action::ToggleStage,
        "Mostrar / ocultar escenario",
    ),
    bind(&[C('b')], "b", Action::Ambient, "Modo ambiente"),
    bind(
        &[C('m')],
        "m",
        Action::Gallery,
        "Galería de arte (Tab cambia)",
    ),
    bind(&[C('M')], "M", Action::ShuffleArt, "Otro arte al azar"),
    bind(&[C('v')], "v", Action::CycleViz, "Cambiar visualizador"),
    bind(
        &[C('V'), C('F'), C('f')],
        "V F",
        Action::FullScreen,
        "Pantalla completa",
    ),
    bind(&[C('x')], "x", Action::CycleMotion, "Animaciones: nivel"),
    bind(
        &[C('c')],
        "c",
        Action::ToggleCover,
        "Mostrar / ocultar carátula",
    ),
    bind(&[C('?')], "?", Action::Help, "Ayuda"),
    bind(&[C('q')], "q Ctrl+C", Action::Quit, "Salir"),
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
