//! The empty library, its scan button and the question before scanning.

use rusonic_cli_app::{Action, Scan, State, Vacancy};
use rusonic_cli_domain::{Text, scanning};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Color, Style},
    text::Line,
    widgets::{Block, Clear, Paragraph, Wrap},
};

use crate::{
    keys::Keymap,
    theme::Theme,
    ui::{Hits, panel, selected},
};

/// Where a label goes, centred on line `y` of `area`.
fn centred(area: Rect, y: u16, label: &str) -> Rect {
    let width = (Line::raw(label).width() as u16).min(area.width);
    Rect {
        x: area.x + (area.width - width) / 2,
        y,
        width,
        height: 1,
    }
    .intersection(area)
}

/// The progress of the scan, while one runs.
pub(crate) fn progress(state: &State) -> Option<String> {
    match state.scan {
        Some(Scan::Running(progress)) => Some(scanning(state.lang, progress.count)),
        _ => None,
    }
}

/// Fills the list of an empty library.
#[allow(clippy::too_many_arguments)]
pub(crate) fn empty(
    f: &mut Frame,
    area: Rect,
    state: &State,
    keys: &Keymap,
    vacancy: Vacancy,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let lang = state.lang;
    let message = match (progress(state), vacancy) {
        (Some(progress), _) => progress,
        (None, Vacancy::Library) => Text::LibraryEmpty.get(lang).into(),
        (None, Vacancy::Hidden) => keys.fill(Text::NothingShown, lang),
        (None, Vacancy::Checking) => Text::Loading.get(lang).into(),
    };
    let message = Paragraph::new(message)
        .style(Style::new().fg(theme.dim))
        .wrap(Wrap { trim: true })
        .centered();
    f.render_widget(message, area);
    if vacancy == Vacancy::Library && state.scan.is_none() {
        let label = keys.fill(Text::ScanButton, lang);
        let button = centred(area, area.y + 2, &label);
        f.render_widget(Paragraph::new(label).style(Style::new().fg(accent)), button);
        hits.scan = button;
    }
}

/// Draws the question over the middle of `area`, if it is being asked.
pub(crate) fn question(
    f: &mut Frame,
    area: Rect,
    state: &State,
    keys: &Keymap,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    if state.scan != Some(Scan::Asking) {
        return;
    }
    let lang = state.lang;
    let width = area.width.saturating_sub(4).min(56);
    let height = 7.min(area.height);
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
    let title = Text::ScanTitle.get(lang).into();
    let inner = panel(f, popup, title, true, accent, theme);
    hits.question = popup;
    let text = Paragraph::new(Text::ScanQuestion.get(lang))
        .wrap(Wrap { trim: true })
        .centered();
    f.render_widget(text, inner);
    let yes = keys.fill(Text::ScanYes, lang);
    let no = keys.fill(Text::ScanDecline, lang);
    hits.confirm = centred(inner, inner.y + 2, &yes);
    hits.cancel = centred(inner, inner.y + 4, &no);
    let style = selected(true, accent, theme);
    f.render_widget(Paragraph::new(yes).style(style), hits.confirm);
    f.render_widget(Paragraph::new(no), hits.cancel);
}

/// The mouse while the question is open. A double click on the button that
/// opened it must not answer it.
pub(crate) fn click(m: MouseEvent, at: Position, double: bool, hits: &Hits) -> Option<Action> {
    if m.kind != MouseEventKind::Down(MouseButton::Left) || double {
        return None;
    }
    if hits.confirm.contains(at) {
        Some(Action::Enter)
    } else if hits.cancel.contains(at) || !hits.question.contains(at) {
        Some(Action::Back)
    } else {
        None
    }
}
