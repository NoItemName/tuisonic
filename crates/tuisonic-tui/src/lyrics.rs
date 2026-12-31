//! The words of the song: beside the cover in the full screen view, and the
//! line being sung in a dialogue box on the stage.

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Paragraph},
};
use tuisonic_app::{Load, State};
use tuisonic_domain::{Lyrics, Text, lyrics_failed};

use crate::{
    theme::Theme,
    ui::{Hits, panel},
};

/// Most lines, and characters of a line, that are shown.
const MAX_LINES: usize = 2000;
const MAX_LINE: usize = 500;

/// Columns `text` takes.
fn columns(text: &str) -> usize {
    Line::raw(text).width()
}

/// Cuts `text` into rows of at most `width` columns, between words if it can.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut row = String::new();
    let text: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control())
        .take(MAX_LINE)
        .collect();
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        if !row.is_empty() && columns(&row) + 1 + columns(word) <= width {
            row.push(' ');
            row.push_str(word);
            continue;
        }
        if !row.is_empty() {
            rows.push(std::mem::take(&mut row));
        }
        // A word wider than a row is cut.
        for c in word.chars() {
            row.push(c);
            if columns(&row) > width && row.chars().count() > 1 {
                row.pop();
                rows.push(std::mem::replace(&mut row, c.to_string()));
            }
        }
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    rows
}

/// The rows of the lyrics, each with the line it belongs to.
fn rows(lyrics: &Lyrics, width: usize) -> Vec<(usize, String)> {
    lyrics
        .lines
        .iter()
        .take(MAX_LINES)
        .enumerate()
        .flat_map(|(i, line)| wrap(&line.text, width).into_iter().map(move |r| (i, r)))
        .collect()
}

/// What to say when there are no words to show.
fn notice(state: &State) -> Option<String> {
    let text = match &state.lyrics.content {
        None => Text::NothingPlaying,
        Some(Load::Loading) => Text::Loading,
        Some(Load::Failed(why)) => return Some(lyrics_failed(state.lang, why)),
        Some(Load::Ready(None)) => Text::NoLyrics,
        Some(Load::Ready(Some(_))) => return None,
    };
    Some(text.get(state.lang).to_owned())
}

/// Draws the lyrics over `area`. Timed ones follow the song; the others stay
/// where they were scrolled to.
pub(crate) fn draw(
    f: &mut Frame,
    area: Rect,
    state: &mut State,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    f.render_widget(Clear, area);
    f.render_widget(
        Block::new().style(Style::new().bg(theme.bg).fg(theme.fg)),
        area,
    );
    let title = Text::Lyrics.get(state.lang).into();
    let inner = panel(f, area, title, true, accent, theme);
    // A column of space at each side.
    let text = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    if text.is_empty() {
        return;
    }
    let width = usize::from(text.width);
    let height = usize::from(text.height);
    if let Some(notice) = notice(state) {
        let lines: Vec<Line> = wrap(&notice, width).into_iter().map(Line::from).collect();
        let style = Style::new().fg(theme.dim);
        f.render_widget(Paragraph::new(lines).style(style).centered(), text);
        return;
    }
    let current = state.lyric_line();
    let Some(Load::Ready(Some(lyrics))) = &state.lyrics.content else {
        return;
    };
    let rows = rows(lyrics, width);
    let last = rows.len().saturating_sub(height);
    let top = if lyrics.synced {
        // The line being sung in the middle.
        let at = current.and_then(|c| rows.iter().position(|(i, _)| *i == c));
        at.map_or(0, |at| at.saturating_sub(height / 2).min(last))
    } else {
        state.lyrics.scroll = state.lyrics.scroll.min(last);
        state.lyrics.scroll
    };
    hits.lyrics = text;
    let mut lines = Vec::new();
    for (i, row) in rows.into_iter().skip(top).take(height) {
        let style = if Some(i) == current {
            Style::new().fg(accent).add_modifier(Modifier::BOLD)
        } else if lyrics.synced {
            Style::new().fg(theme.dim)
        } else {
            Style::new()
        };
        hits.lyric_times.push(lyrics.lines[i].at);
        lines.push(Line::from(Span::styled(row, style)));
    }
    f.render_widget(Paragraph::new(lines).centered(), text);
}

/// Most columns of a row of the dialogue box, so that it reads at a glance.
const BOX_COLUMNS: u16 = 56;
/// Rows of words it has when there is room; a long line gets one more.
const BOX_ROWS: u16 = 2;

/// Where the dialogue box goes on a stage at `area` for a text of `rows`
/// rows: at the bottom and never over more than a fifth of it, to leave the
/// character's face in sight. `None` if that is too little.
fn box_area(area: Rect, rows: u16) -> Option<Rect> {
    let most = (area.height / 5).saturating_sub(2).min(BOX_ROWS + 1);
    if most == 0 || area.width < 24 {
        return None;
    }
    let height = rows.clamp(BOX_ROWS.min(most), most) + 2;
    let width = area.width.min(BOX_COLUMNS + 4);
    Some(Rect {
        x: area.x + (area.width - width) / 2,
        y: area.bottom() - height,
        width,
        height,
    })
}

/// Draws the line being sung over the stage at `area`, as what the character
/// says.
pub(crate) fn words(f: &mut Frame, area: Rect, state: &State, accent: Color, theme: Theme) {
    let line = state
        .sung_line()
        .and_then(|at| state.lyrics_text()?.lines.get(at));
    let (Some(line), Some(widest)) = (line, box_area(area, u16::MAX)) else {
        return;
    };
    let mut rows = wrap(line.text.trim(), usize::from(widest.width - 4));
    let room = usize::from(widest.height - 2);
    if rows.len() > room {
        rows.truncate(room);
        if let Some(last) = rows.last_mut() {
            while columns(last) + 1 > usize::from(widest.width - 4) {
                last.pop();
            }
            last.push('…');
        }
    }
    let Some(place) = box_area(area, rows.len() as u16) else {
        return;
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(accent))
        .style(Style::new().bg(theme.bg).fg(theme.fg));
    let inner = block.inner(place);
    f.render_widget(Clear, place);
    f.render_widget(block, place);
    let text = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let lines: Vec<Line> = rows.into_iter().map(Line::from).collect();
    f.render_widget(Paragraph::new(lines).style(bold), text);
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn long_lines_break_between_words_and_long_words_anywhere() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
        assert_eq!(wrap("a\tb\u{1b}[0m", 20), ["a b[0m"]);
        assert_eq!(wrap("", 5), [""]);
        // A character wider than the row still makes progress.
        assert_eq!(wrap("歌詞", 1), ["歌", "詞"]);
    }
}
