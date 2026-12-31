//! The command palette: every action that can be used now, found by name.

use rusonic_cli_app::{Action, State};
use rusonic_cli_domain::{MAX_RATING, Text, rating_entry, scene_entry, section_entry, theme_entry};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};

use crate::{
    keys::Keymap,
    stage::{KINDS, Scenery},
    theme::Theme,
    ui::{Hits, fit_line, follow, panel, selected},
};

/// The open palette.
#[derive(Debug, Default)]
pub(crate) struct Palette {
    /// What was typed.
    pub(crate) query: String,
    /// Highlighted match.
    pub(crate) cursor: usize,
}

/// One command.
pub(crate) struct Entry {
    pub(crate) name: String,
    /// Its shortcut, empty when it has none.
    pub(crate) keys: String,
    pub(crate) action: Action,
}

/// What a key or the mouse asked of the palette.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    Stay,
    Close,
    /// Close and do this.
    Run(Action),
}

/// Every command that can be used now. `stage` says it is on screen.
pub(crate) fn entries(state: &State, keys: &Keymap, scenery: &Scenery, stage: bool) -> Vec<Entry> {
    let lang = state.lang;
    let mut out = Vec::new();
    for bound in keys.bound() {
        let binding = bound.binding;
        let action = binding.action;
        let art = action == Action::ShuffleArt;
        if action == Action::CommandPalette || !state.usable(action) || (art && !stage) {
            continue;
        }
        let name = match action {
            Action::Go(section) => section_entry(lang, state.section_title(section)),
            Action::ToggleSidebar => Text::ToggleLibrary.get(lang).into(),
            _ => keys.fill(binding.help, lang),
        };
        let keys = bound.label(lang);
        let keys = if keys == "—" { String::new() } else { keys };
        out.push(Entry { name, keys, action });
    }
    let plain = |name: String, action: Action| Entry {
        name,
        keys: String::new(),
        action,
    };
    if state.usable(Action::SetRating(0)) {
        for stars in (0..=MAX_RATING).rev() {
            out.push(plain(rating_entry(lang, stars), Action::SetRating(stars)));
        }
    }
    for (i, theme) in state.themes.iter().enumerate() {
        out.push(plain(theme_entry(lang, theme), Action::SetTheme(i)));
    }
    if stage {
        for (i, title) in scenery.titles(KINDS[1]).iter().enumerate() {
            out.push(plain(scene_entry(lang, title), Action::SetScene(i)));
        }
    }
    out
}

/// Lower case and without accents, one character for each.
fn fold(text: &str) -> Vec<char> {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// How well one word matches, lower being better: the kind of match, then the
/// letters skipped, then where it starts.
fn score(name: &[char], word: &[char]) -> Option<(u8, usize, usize)> {
    let starts = |i: usize| i == 0 || !name[i - 1].is_alphanumeric();
    let found = |i: &usize| name[*i..].starts_with(word);
    let whole = 0..name.len();
    if let Some(i) = whole.clone().filter(found).find(|&i| starts(i)) {
        return Some((u8::from(i > 0), 0, i));
    }
    if let Some(i) = whole.clone().find(found) {
        return Some((2, 0, i));
    }
    // The initials of the words, in order.
    let mut wanted = word.iter().peekable();
    let mut first = None;
    for i in whole.clone().filter(|&i| starts(i)) {
        if wanted.next_if(|c| **c == name[i]).is_some() {
            first.get_or_insert(i);
        }
    }
    if wanted.peek().is_none() {
        return Some((3, 0, first?));
    }
    // Scattered letters: the tightest run of them.
    whole
        .filter(|&i| word.first() == Some(&name[i]))
        .filter_map(|from| {
            let mut at = from;
            for c in word {
                at += name[at..].iter().position(|n| n == c)? + 1;
            }
            Some((4, at - from - word.len(), from))
        })
        .min()
}

/// The entries matching `query`, best first; all of them when it is empty.
/// Every word typed has to match.
pub(crate) fn matches(mut entries: Vec<Entry>, query: &str) -> Vec<Entry> {
    let words: Vec<Vec<char>> = query.split_whitespace().map(fold).collect();
    if words.is_empty() {
        return entries;
    }
    let mut ranked: Vec<_> = entries
        .drain(..)
        .filter_map(|entry| {
            let name = fold(&entry.name);
            let mut total = (0, 0, 0);
            for word in &words {
                let (kind, gaps, start) = score(&name, word)?;
                total = (total.0.max(kind), total.1 + gaps, total.2 + start);
            }
            Some((total, entry))
        })
        .collect();
    // Stable: ties keep the order of the help.
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, entry)| entry).collect()
}

impl Palette {
    fn move_by(&mut self, delta: isize, len: usize) {
        let last = len.saturating_sub(1) as isize;
        self.cursor = (self.cursor as isize + delta).clamp(0, last) as usize;
    }

    fn run(&self, found: &[Entry]) -> Outcome {
        found
            .get(self.cursor)
            .map_or(Outcome::Stay, |e| Outcome::Run(e.action))
    }

    /// Handles a key; `found` are the current matches.
    pub(crate) fn key(&mut self, key: KeyEvent, found: &[Entry]) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let len = found.len();
        match key.code {
            // AltGr arrives as Ctrl+Alt on some terminals and types characters.
            KeyCode::Char(c) if ctrl == alt => {
                self.query.push(c);
                self.cursor = 0;
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.cursor = 0;
            }
            KeyCode::Up | KeyCode::BackTab => self.move_by(-1, len),
            KeyCode::Down | KeyCode::Tab => self.move_by(1, len),
            KeyCode::PageUp => self.move_by(-10, len),
            KeyCode::PageDown => self.move_by(10, len),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = len.saturating_sub(1),
            KeyCode::Enter => return self.run(found),
            KeyCode::Esc => return Outcome::Close,
            _ => {}
        }
        Outcome::Stay
    }

    /// Handles the mouse: a click runs a command or, outside, closes.
    pub(crate) fn mouse(&mut self, m: MouseEvent, found: &[Entry], hits: &Hits) -> Outcome {
        let at = Position::new(m.column, m.row);
        match m.kind {
            MouseEventKind::ScrollUp => self.move_by(-1, found.len()),
            MouseEventKind::ScrollDown => self.move_by(1, found.len()),
            MouseEventKind::Down(MouseButton::Left) => {
                if !hits.palette.contains(at) {
                    return Outcome::Close;
                }
                if hits.palette_rows.contains(at) {
                    let row = hits.palette_scroll + usize::from(at.y - hits.palette_rows.y);
                    if let Some(entry) = found.get(row) {
                        return Outcome::Run(entry.action);
                    }
                }
            }
            _ => {}
        }
        Outcome::Stay
    }
}

/// Draws the palette over the middle of `area`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    f: &mut Frame,
    area: Rect,
    state: &State,
    palette: &Palette,
    found: &[Entry],
    keys: &Keymap,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let lang = state.lang;
    let width = area.width.saturating_sub(4).min(64);
    let height = area.height.saturating_sub(2).min(18);
    let popup = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    f.render_widget(Clear, popup);
    f.render_widget(
        Block::new().style(Style::new().bg(theme.bg).fg(theme.fg)),
        popup,
    );
    let title = keys.fill(Text::PaletteTitle, lang);
    let inner = panel(f, popup, title, true, accent, theme);
    hits.palette = popup;
    let line = |y: u16| Rect {
        y,
        height: 1,
        ..inner
    };

    // Keep the end of a long query in view.
    let room = usize::from(inner.width.saturating_sub(5));
    let mut shown = palette.query.as_str();
    while Line::raw(shown).width() > room {
        let mut rest = shown.chars();
        rest.next();
        shown = rest.as_str();
    }
    let query = Line::from(vec![
        Span::styled(" › ", Style::new().fg(accent)),
        Span::raw(shown),
        Span::styled("█", Style::new().fg(accent)),
    ]);
    f.render_widget(Paragraph::new(query), line(inner.y));

    let rows = Rect {
        y: inner.y + 1,
        height: inner.height.saturating_sub(1),
        ..inner
    };
    if found.is_empty() {
        let none = Paragraph::new(Text::NoResults.get(lang)).style(Style::new().fg(theme.dim));
        f.render_widget(none.centered(), line(rows.y));
        return;
    }
    let cursor = palette.cursor.min(found.len() - 1);
    let scroll = follow(0, cursor, usize::from(rows.height), found.len());
    hits.palette_rows = rows;
    hits.palette_scroll = scroll;
    for (y, (i, entry)) in (rows.top()..rows.bottom()).zip(found.iter().enumerate().skip(scroll)) {
        let chosen = i == cursor;
        let style = if chosen {
            selected(true, accent, theme)
        } else {
            Style::new()
        };
        let keys = Line::raw(entry.keys.as_str());
        // A space on each side of the keys, and at most half the row.
        let side = (keys.width() as u16 + 2).min(rows.width / 2);
        let name = Rect {
            width: rows.width - side,
            ..line(y)
        };
        let right = Rect {
            x: name.right(),
            width: side,
            ..line(y)
        };
        f.buffer_mut().set_style(line(y), style);
        let text = fit_line(vec![Span::raw(format!(" {}", entry.name))], name.width);
        f.render_widget(Paragraph::new(text), name);
        let keys = fit_line(
            vec![Span::raw(format!(" {}", entry.keys))],
            right.width.saturating_sub(1),
        );
        let dim = if chosen {
            Style::new()
        } else {
            Style::new().fg(theme.dim)
        };
        f.render_widget(Paragraph::new(keys).style(dim), right);
    }
}

#[cfg(test)]
mod tests;
