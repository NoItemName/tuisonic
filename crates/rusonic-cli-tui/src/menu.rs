//! The context menu: what can be done with one row.

use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};
use rusonic_cli_app::{Action, Command, MenuEntry, State, Subject};
use rusonic_cli_domain::{MAX_RATING, Text};

use crate::{
    keys::Keymap,
    theme::Theme,
    ui::{Hits, fit_line, follow, panel, selected},
};

/// What a click or the wheel asks of the open menu, if anything.
pub(crate) fn mouse(m: MouseEvent, hits: &Hits) -> Option<Action> {
    let at = Position::new(m.column, m.row);
    match m.kind {
        MouseEventKind::ScrollUp => Some(Action::Scroll(rusonic_cli_app::Focus::List, -1)),
        MouseEventKind::ScrollDown => Some(Action::Scroll(rusonic_cli_app::Focus::List, 1)),
        MouseEventKind::Down(MouseButton::Left | MouseButton::Right) => {
            if !hits.menu.contains(at) {
                Some(Action::MenuClose)
            } else if m.kind == MouseEventKind::Down(MouseButton::Left)
                && hits.menu_rows.contains(at)
            {
                let row = hits.menu_scroll + usize::from(at.y - hits.menu_rows.y);
                Some(Action::MenuChoose(row))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn label(state: &State, subject: &Subject, entry: MenuEntry) -> String {
    let lang = state.lang;
    let text = match entry {
        MenuEntry::Stars(n) => {
            let now = subject.mark().rating.unwrap_or(0);
            let mark = if n == now { "●" } else { " " };
            return if n == 0 {
                format!("{mark} {}", Text::NoRating.get(lang))
            } else {
                let full = "★".repeat(usize::from(n));
                let empty = "☆".repeat(usize::from(MAX_RATING - n));
                format!("{mark} {full}{empty}")
            };
        }
        MenuEntry::Command(command) => match command {
            Command::Play => Text::MenuPlay,
            Command::Append => Text::MenuAppend,
            Command::PlayNext => Text::PlayNext,
            Command::Open => Text::MenuOpen,
            Command::GoArtist => Text::MenuGoArtist,
            Command::GoAlbum => Text::MenuGoAlbum,
            Command::Favorite if subject.mark().starred => Text::MenuUnstar,
            Command::Favorite => Text::MenuStar,
            Command::Rate => Text::RateRow,
            Command::Remove => Text::Remove,
            Command::AddToList => Text::AddToList,
            Command::AddQueueToList => Text::AddQueueToList,
            Command::RenameList => Text::RenameList,
            Command::DeleteList => Text::DeleteList,
            Command::MoveUp => Text::MoveUp,
            Command::MoveDown => Text::MoveDown,
            Command::RemoveFromList => Text::RemoveFromList,
        },
    };
    text.get(lang).into()
}

/// The key that does the same as `entry` while the menu is open.
fn shortcut(state: &State, keys: &Keymap, entry: MenuEntry) -> String {
    let MenuEntry::Command(command) = entry else {
        return String::new();
    };
    let (action, usual) = match command {
        Command::Append => (Action::Append, 'a'),
        Command::PlayNext => (Action::PlayNext, 'A'),
        Command::Favorite => (Action::ToggleFavorite, 's'),
        Command::Rate => (Action::Rate, 'R'),
        Command::Remove => (Action::Remove, 'd'),
        Command::AddToList => (Action::AddToPlaylist, 'P'),
        Command::AddQueueToList => (Action::AddQueueToPlaylist, 'Q'),
        Command::RenameList => (Action::RenamePlaylist, 'E'),
        Command::DeleteList => (Action::DeletePlaylist, 'D'),
        Command::MoveUp => (Action::MoveUp, 'K'),
        Command::MoveDown => (Action::MoveDown, 'J'),
        Command::RemoveFromList => (Action::RemoveFromPlaylist, 'X'),
        // Enter chooses the highlighted entry, so it names no other one.
        Command::Play | Command::Open | Command::GoArtist | Command::GoAlbum => {
            return String::new();
        }
    };
    keys.hint(action, KeyCode::Char(usual), state.lang)
        .unwrap_or_default()
}

/// Where the menu goes: at `anchor` if it fits there, moved inside otherwise.
fn place(area: Rect, anchor: Position, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    let x = anchor.x.min(area.right() - width);
    // Under the row; above it when there is no room.
    let below = anchor.y.saturating_add(1);
    let y = if below + height <= area.bottom() {
        below
    } else {
        anchor.y.saturating_sub(height).max(area.y)
    };
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// Draws the open menu next to `anchor`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    f: &mut Frame,
    area: Rect,
    anchor: Position,
    state: &State,
    keys: &Keymap,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let Some(menu) = &state.menu else { return };
    let entries = menu.entries(!state.no_favorites);
    let rows: Vec<(String, String)> = entries
        .iter()
        .map(|&e| (label(state, &menu.subject, e), shortcut(state, keys, e)))
        .collect();
    let widest = rows
        .iter()
        .map(|(name, key)| Line::raw(name.as_str()).width() + Line::raw(key.as_str()).width())
        .max()
        .unwrap_or(0);
    let title = menu.subject.name().to_owned();
    // Borders, margins and the gap before the key.
    let width = (widest + 6).max(Line::raw(title.as_str()).width() + 6);
    let width = (width.min(44)) as u16;
    let popup = place(area, anchor, width, rows.len() as u16 + 2);
    f.render_widget(Clear, popup);
    f.render_widget(
        Block::new().style(Style::new().bg(theme.bg).fg(theme.fg)),
        popup,
    );
    let inner = panel(f, popup, title, true, accent, theme);
    hits.menu = popup;
    hits.menu_rows = inner;
    let cursor = menu.cursor.min(rows.len().saturating_sub(1));
    let scroll = follow(0, cursor, usize::from(inner.height), rows.len());
    hits.menu_scroll = scroll;
    for (y, (i, (name, key))) in
        (inner.top()..inner.bottom()).zip(rows.into_iter().enumerate().skip(scroll))
    {
        let line = Rect {
            y,
            height: 1,
            ..inner
        };
        let style = if i == cursor {
            selected(true, accent, theme)
        } else {
            Style::new()
        };
        f.buffer_mut().set_style(line, style);
        let side = Line::raw(key.as_str()).width() as u16 + 1;
        let left = Rect {
            width: line.width.saturating_sub(side),
            ..line
        };
        let right = Rect {
            x: left.right(),
            width: line.width - left.width,
            ..line
        };
        let text = fit_line(vec![Span::raw(format!(" {name}"))], left.width);
        f.render_widget(Paragraph::new(text), left);
        let dim = if i == cursor {
            Style::new()
        } else {
            Style::new().fg(theme.dim)
        };
        f.render_widget(Paragraph::new(key).style(dim), right);
    }
}
