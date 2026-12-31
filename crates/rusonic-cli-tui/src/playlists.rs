//! The questions of playlist editing: which list, what name, whether to delete.

use rusonic_cli_app::{Action, Dialog, Focus, Load, Naming, State};
use rusonic_cli_domain::{Text, delete_question};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Wrap},
};

use crate::{
    theme::Theme,
    ui::{Hits, fit_line, follow, panel, selected},
};

/// What a key does while a name is typed: the letters are text there.
pub(crate) fn name_key(key: KeyEvent) -> Option<Action> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Char('c') if ctrl && !alt => Some(Action::Quit),
        // AltGr arrives as Ctrl+Alt on some terminals and types characters.
        KeyCode::Char(c) if ctrl == alt => Some(Action::DialogChar(c)),
        KeyCode::Backspace => Some(Action::DialogErase),
        KeyCode::Enter => Some(Action::Enter),
        KeyCode::Esc => Some(Action::Back),
        _ => None,
    }
}

/// What a click or the wheel asks of the open dialog.
pub(crate) fn mouse(m: MouseEvent, hits: &Hits) -> Option<Action> {
    let at = Position::new(m.column, m.row);
    match m.kind {
        MouseEventKind::ScrollUp => Some(Action::Scroll(Focus::List, -1)),
        MouseEventKind::ScrollDown => Some(Action::Scroll(Focus::List, 1)),
        MouseEventKind::Down(MouseButton::Left) => {
            if !hits.dialog.contains(at) {
                Some(Action::Back)
            } else if hits.dialog_rows.contains(at) {
                let row = hits.dialog_scroll + usize::from(at.y - hits.dialog_rows.y);
                Some(Action::DialogChoose(row))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// An empty bordered box of this size in the middle of `area`.
#[allow(clippy::too_many_arguments)]
fn boxed(
    f: &mut Frame,
    area: Rect,
    (width, height): (u16, u16),
    title: String,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) -> Rect {
    let width = width.min(area.width.saturating_sub(4));
    let height = height.min(area.height);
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
    hits.dialog = popup;
    panel(f, popup, title, true, accent, theme)
}

/// One line per row, the highlighted one marked; they can be clicked.
fn rows(
    f: &mut Frame,
    area: Rect,
    names: &[String],
    cursor: usize,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let scroll = follow(0, cursor, usize::from(area.height), names.len());
    hits.dialog_rows = Rect {
        height: area
            .height
            .min(u16::try_from(names.len()).unwrap_or(u16::MAX)),
        ..area
    };
    hits.dialog_scroll = scroll;
    for (y, (i, name)) in (area.top()..area.bottom()).zip(names.iter().enumerate().skip(scroll)) {
        let line = Rect {
            y,
            height: 1,
            ..area
        };
        if i == cursor {
            f.buffer_mut()
                .set_style(line, selected(true, accent, theme));
        }
        let text = fit_line(vec![Span::raw(format!(" {name}"))], line.width);
        f.render_widget(Paragraph::new(text), line);
    }
}

/// Draws the open dialog over the middle of `area`.
pub(crate) fn draw(
    f: &mut Frame,
    area: Rect,
    state: &State,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let lang = state.lang;
    match &state.dialog {
        None => {}
        Some(Dialog::Pick(picker)) => {
            let mut names = vec![Text::NewList.get(lang).to_owned()];
            names.extend(picker.offered().iter().map(|p| match p.song_count {
                Some(n) => format!("{} ({n})", p.name),
                None => p.name.clone(),
            }));
            let loading = matches!(picker.lists, Load::Loading);
            let height = names.len() + 2 + usize::from(loading);
            let height = u16::try_from(height).unwrap_or(u16::MAX).min(16);
            let title = Text::ChooseListTitle.get(lang).into();
            let mut inner = boxed(f, area, (52, height), title, accent, theme, hits);
            if loading && inner.height > 1 {
                inner.height -= 1;
                let note = Rect {
                    y: inner.bottom(),
                    height: 1,
                    ..inner
                };
                let text = Paragraph::new(format!(" {}", Text::Loading.get(lang)));
                f.render_widget(text.style(Style::new().fg(theme.dim)), note);
            }
            rows(f, inner, &names, picker.cursor, accent, theme, hits);
        }
        Some(Dialog::Name { naming, text }) => {
            let title = match naming {
                Naming::New(_) => Text::NewListTitle,
                Naming::Rename { .. } => Text::RenameListTitle,
            };
            let inner = boxed(
                f,
                area,
                (56, 3),
                title.get(lang).into(),
                accent,
                theme,
                hits,
            );
            // Keep the end of a long name in view.
            let room = usize::from(inner.width.saturating_sub(5));
            let mut shown = text.as_str();
            while Line::raw(shown).width() > room {
                let mut rest = shown.chars();
                rest.next();
                shown = rest.as_str();
            }
            let line = Line::from(vec![
                Span::styled(" › ", Style::new().fg(accent)),
                Span::raw(shown),
                Span::styled("█", Style::new().fg(accent)),
            ]);
            f.render_widget(Paragraph::new(line), inner);
        }
        Some(Dialog::Delete { name, yes, .. }) => {
            let title = Text::DeleteListTitle.get(lang).into();
            let inner = boxed(f, area, (56, 8), title, accent, theme, hits);
            let question = Rect {
                height: inner.height.saturating_sub(2),
                ..inner
            };
            let text = Paragraph::new(delete_question(lang, name))
                .wrap(Wrap { trim: true })
                .centered();
            f.render_widget(text, question);
            let answers = Rect {
                y: question.bottom(),
                height: inner.height - question.height,
                ..inner
            };
            let names = [Text::DeleteYes, Text::DeleteNo].map(|t| t.get(lang).to_owned());
            rows(f, answers, &names, usize::from(!*yes), accent, theme, hits);
        }
    }
}
