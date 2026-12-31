//! The settings panel: what it shows and what the mouse does on it.

use std::cmp::Ordering;

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};
use tuisonic_app::{Action, Motion, Repeat, Setting, State, Viz};
use tuisonic_domain::{Browse, GainMode, Lang, MusicFolder, Text};

use crate::{
    theme::Theme,
    ui::{Hits, View, fit_line, follow, panel, selected},
};

/// Columns of the names, the longest one plus a gap.
const NAMES: usize = 15;
/// The note and the three facts under the options.
const FOOTER: u16 = 4;

fn name(setting: Setting) -> Text {
    match setting {
        Setting::Volume => Text::SettingVolume,
        Setting::Shuffle => Text::Shuffle,
        Setting::Repeat => Text::Repeat,
        Setting::ReplayGain => Text::SettingReplayGain,
        Setting::Sidebar => Text::Library,
        Setting::Stage => Text::Stage,
        Setting::Cover => Text::SettingCover,
        Setting::Words => Text::SettingWords,
        Setting::Viz => Text::SettingViz,
        Setting::Motion => Text::SettingMotion,
        Setting::Character => Text::SettingCharacter,
        Setting::Scene => Text::SettingScene,
        Setting::Browse => Text::SettingBrowse,
        Setting::Theme => Text::SettingTheme,
        Setting::Scrobble => Text::SettingScrobble,
    }
}

fn value(setting: Setting, state: &State, view: &View<'_>) -> String {
    let lang: Lang = state.lang;
    let on = |yes: bool| if yes { Text::ValueOn } else { Text::ValueOff };
    let shown = |hidden: bool| {
        if hidden {
            Text::ValueHidden
        } else {
            Text::ValueShown
        }
    };
    let art = |tab: usize| {
        let pinned = view.scenery.pinned_title(tab);
        pinned.unwrap_or_else(|| Text::AtRandom.get(lang).into())
    };
    let text = match setting {
        Setting::Volume => {
            return format!("{} %", (state.status.volume * 100.0).round() as u32);
        }
        Setting::Character => return art(0),
        Setting::Scene => return art(1),
        Setting::Theme => return state.theme_name().into(),
        Setting::Shuffle => on(state.queue.shuffle),
        Setting::Scrobble => on(state.scrobble),
        Setting::Repeat => match state.queue.repeat {
            Repeat::Off => Text::ValueOff,
            Repeat::All => Text::ValueAll,
            Repeat::One => Text::ValueOne,
        },
        Setting::ReplayGain => match state.replaygain {
            GainMode::Off => Text::ValueOff,
            GainMode::Track => Text::GainTrack,
            GainMode::Album => Text::GainAlbum,
        },
        Setting::Sidebar => shown(state.hide_sidebar),
        Setting::Stage => shown(state.hide_stage),
        Setting::Cover => shown(state.hide_cover),
        Setting::Words => shown(state.hide_words),
        Setting::Viz => match state.viz {
            Viz::Spectrum => Text::VizSpectrum,
            Viz::Mirror => Text::VizMirror,
            Viz::Scope => Text::VizScope,
            Viz::Off => Text::VizOff,
        },
        Setting::Motion => match state.motion {
            Motion::Full => Text::MotionFull,
            Motion::Reduced => Text::MotionReduced,
            Motion::Off => Text::MotionOff,
        },
        Setting::Browse => match state.browse {
            Browse::Tags => Text::ByTags,
            Browse::Folders => Text::ByFolders,
        },
    };
    text.get(lang).into()
}

/// A name and its value, cut to `width`.
fn entry<'a>(label: &str, value: String, width: u16) -> Line<'a> {
    fit_line(
        vec![Span::raw(format!(" {label:<NAMES$}")), Span::raw(value)],
        width,
    )
}

/// The line of the option at `row`: a header separates the folders from the
/// settings above them.
fn line_of(row: usize) -> usize {
    row + usize::from(row >= Setting::ALL.len())
}

/// The option shown on `line`, unless it is the header.
fn row_of(line: usize) -> Option<usize> {
    match line.cmp(&Setting::ALL.len()) {
        Ordering::Less => Some(line),
        Ordering::Equal => None,
        Ordering::Greater => Some(line - 1),
    }
}

/// A library root and its switch.
fn folder_entry<'a>(root: &MusicFolder, state: &State, width: u16) -> Line<'a> {
    let switch = if state.hidden_folders.contains(root.id.as_str()) {
        Text::ValueHidden
    } else {
        Text::ValueShown
    };
    let mut label = root.name.clone();
    // A long name still needs a gap before its value.
    if label.chars().count() >= NAMES {
        label.push(' ');
    }
    entry(&label, switch.get(state.lang).into(), width)
}

/// Draws the panel over the middle of `area`, if it is open.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    f: &mut Frame,
    area: Rect,
    state: &State,
    view: &View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let Some(cursor) = state.settings_panel else {
        return;
    };
    // The settings, the header and the folders or the note that there are none.
    let options = Setting::ALL.len() + 1 + state.music_folders.len().max(1);
    let width = area.width.saturating_sub(4).min(72);
    let height = (options as u16 + FOOTER + 2).min(area.height);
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
    let title = view.keys.fill(Text::SettingsTitle, state.lang);
    let inner = panel(f, popup, title, true, accent, theme);
    hits.settings = popup;

    // A short terminal scrolls the options; the facts stay put.
    let rows = Rect {
        height: inner.height.saturating_sub(FOOTER).min(options as u16),
        ..inner
    };
    let scroll = follow(0, line_of(cursor), usize::from(rows.height), options);
    hits.settings_rows = rows;
    hits.settings_scroll = scroll;
    let line = |y: u16| {
        Rect {
            y,
            height: 1,
            ..inner
        }
        .intersection(inner)
    };
    let dim = Style::new().fg(theme.dim);
    for (y, at) in (rows.top()..rows.bottom()).zip(scroll..options) {
        let row = row_of(at);
        let style = if row == Some(cursor) {
            selected(true, accent, theme)
        } else {
            Style::new()
        };
        let (text, style) = match row {
            None => {
                let header = format!(" ── {}", Text::FoldersHeader.get(state.lang));
                (fit_line(vec![Span::raw(header)], inner.width), dim)
            }
            Some(i) => match Setting::ALL.get(i) {
                Some(&setting) => {
                    let label = name(setting).get(state.lang);
                    let value = value(setting, state, view);
                    (entry(label, value, inner.width), style)
                }
                None => match state.music_folders.get(i - Setting::ALL.len()) {
                    Some(root) => (folder_entry(root, state, inner.width), style),
                    None => {
                        let empty = if state.folders_fetch.is_some() {
                            Text::Loading
                        } else {
                            Text::NoFolders
                        };
                        let note = format!(" {}", empty.get(state.lang));
                        (fit_line(vec![Span::raw(note)], inner.width), dim)
                    }
                },
            },
        };
        f.render_widget(Paragraph::new(text).style(style), line(y));
    }
    let note = format!(" ── {}", Text::ReadOnlyNote.get(state.lang));
    f.render_widget(Paragraph::new(note).style(dim), line(rows.bottom()));
    let facts = [
        (Text::ConfigFile, view.about.config_file.clone()),
        (Text::Language, Text::LanguageName.get(state.lang).into()),
        (Text::Server, view.about.server.clone()),
    ];
    for (y, (label, fact)) in (rows.bottom() + 1..).zip(facts) {
        let text = entry(label.get(state.lang), fact, inner.width);
        f.render_widget(Paragraph::new(text).style(dim), line(y));
    }
}

/// The mouse while the panel is open.
pub(crate) fn click(m: MouseEvent, at: Position, hits: &Hits) -> Option<Action> {
    match m.kind {
        MouseEventKind::ScrollUp => Some(Action::SettingsMove(-1)),
        MouseEventKind::ScrollDown => Some(Action::SettingsMove(1)),
        MouseEventKind::Down(MouseButton::Left) => {
            if !hits.settings.contains(at) {
                Some(Action::CloseSettings)
            } else if hits.settings_rows.contains(at) {
                let line = hits.settings_scroll + usize::from(at.y - hits.settings_rows.y);
                row_of(line).map(Action::SettingsActivate)
            } else {
                None
            }
        }
        _ => None,
    }
}
